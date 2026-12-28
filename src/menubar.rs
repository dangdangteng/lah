//! macOS 顶部状态栏小图标与下拉菜单。
//! macOS status-bar icon and drop-down menu.

/// 状态栏与原生菜单触发的动作。
/// Actions triggered by the status-bar and native application menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    Chat,
    Studio,
    Search,
    ExportChat,
    Settings,
    ToggleDockIcon,
    Quit,
}

/// 菜单项固定顺序，与 `install` 的 `labels` 一一对应。
/// Fixed menu order, matching the `labels` passed to `install`.
pub const MENU_ACTIONS: [MenuAction; 7] = [
    MenuAction::Chat,
    MenuAction::Studio,
    MenuAction::Search,
    MenuAction::ExportChat,
    MenuAction::Settings,
    MenuAction::ToggleDockIcon,
    MenuAction::Quit,
];

/// 状态栏模板图标边长（像素）。
/// Side length of the status-bar template icon in pixels.
pub const ICON_SIZE: usize = 18;

/// 菜单项的 Objective-C tag，用于在回调中还原动作。
/// Objective-C tag used to recover the action in the menu callback.
pub fn action_tag(action: MenuAction) -> isize {
    match action {
        MenuAction::Chat => 1,
        MenuAction::Studio => 2,
        MenuAction::Search => 3,
        MenuAction::ExportChat => 4,
        MenuAction::Settings => 5,
        MenuAction::ToggleDockIcon => 6,
        MenuAction::Quit => 7,
    }
}

/// 由 Objective-C tag 还原菜单动作。
/// Recovers a menu action from its Objective-C tag.
pub fn action_from_tag(tag: isize) -> Option<MenuAction> {
    MENU_ACTIONS
        .iter()
        .copied()
        .find(|action| action_tag(*action) == tag)
}

/// 生成 18×18 RGBA 模板图标：圆角对话气泡与两点，白色由系统着色。
/// Builds an 18×18 RGBA template icon: a rounded speech bubble with two dots.
pub fn icon_rgba() -> Vec<u8> {
    let mut pixels = vec![0u8; ICON_SIZE * ICON_SIZE * 4];
    for y in 0..ICON_SIZE {
        for x in 0..ICON_SIZE {
            let alpha = if rounded_box(x, y, 2, 2, 15, 15, 4) && !rounded_box(x, y, 4, 4, 13, 13, 2)
                || (x as isize - 6).pow(2) + (y as isize - 8).pow(2) <= 1
                || (x as isize - 11).pow(2) + (y as isize - 8).pow(2) <= 1
                || ((6..=11).contains(&x) && y == 11)
                || (x == 13 && y == 15)
                || (x == 14 && y == 14)
                || (x == 15 && y == 13)
            {
                255
            } else {
                0
            };
            let offset = (y * ICON_SIZE + x) * 4;
            pixels[offset..offset + 4].copy_from_slice(&[255, 255, 255, alpha]);
        }
    }
    pixels
}

/// 判断点是否位于圆角矩形内。
/// Checks whether a point lies inside a rounded rectangle.
fn rounded_box(x: usize, y: usize, x0: usize, y0: usize, x1: usize, y1: usize, r: usize) -> bool {
    if x < x0 || x > x1 || y < y0 || y > y1 {
        return false;
    }
    let cx = x.clamp(x0 + r, x1 - r);
    let cy = y.clamp(y0 + r, y1 - r);
    (x as i32 - cx as i32).pow(2) + (y as i32 - cy as i32).pow(2) <= (r * r) as i32
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{ICON_SIZE, MENU_ACTIONS, MenuAction, action_tag, icon_rgba};
    use async_channel::{Receiver, Sender, bounded};
    use objc2::declare::ClassBuilder;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, NSObject, Sel};
    use objc2::{ClassType, msg_send_id, sel};
    use objc2_app_kit::{
        NSBitmapImageRep, NSCalibratedRGBColorSpace, NSImage, NSMenu, NSMenuItem, NSStatusBar,
        NSStatusItem,
    };
    use objc2_foundation::{MainThreadMarker, NSSize, NSString};
    use std::cell::RefCell;
    use std::ptr;
    use std::sync::OnceLock;
    static MENU_CHANNEL: OnceLock<(Sender<MenuAction>, Receiver<MenuAction>)> = OnceLock::new();

    thread_local! {
        static STATUS_ITEM: RefCell<Option<Retained<NSStatusItem>>> = const { RefCell::new(None) };
        static MENU: RefCell<Option<Retained<NSMenu>>> = const { RefCell::new(None) };
        static TARGET: RefCell<Option<Retained<NSObject>>> = const { RefCell::new(None) };
    }

    /// 接收状态栏菜单动作的通道。
    /// Channel receiving status-bar menu actions.
    pub fn subscribe() -> Receiver<MenuAction> {
        MENU_CHANNEL
            .get_or_init(|| bounded::<MenuAction>(16))
            .1
            .clone()
    }

    unsafe extern "C" fn menu_clicked(_this: &NSObject, _cmd: Sel, sender: &NSMenuItem) {
        let tag = unsafe { sender.tag() };
        if let Some(action) = super::action_from_tag(tag)
            && let Some((tx, _)) = MENU_CHANNEL.get()
        {
            let _ = tx.try_send(action);
        }
    }

    fn target_class() -> &'static AnyClass {
        static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
        CLASS.get_or_init(|| {
            let mut builder = ClassBuilder::new("IsMeMenuTarget", NSObject::class())
                .expect("IsMeMenuTarget class already registered");
            unsafe {
                builder.add_method(
                    sel!(menuClicked:),
                    menu_clicked as unsafe extern "C" fn(_, _, _),
                );
            }
            builder.register()
        })
    }

    /// 由纯像素数组生成 macOS 模板图标。
    /// Builds a macOS template image from the raw RGBA pixels.
    unsafe fn template_icon(mtm: MainThreadMarker) -> Option<Retained<NSImage>> {
        // 让 AppKit 分配位图缓冲（planes 传 NULL），避免外部 Vec 释放后留下悬垂指针。
        // Pass NULL planes so AppKit owns the bitmap buffer; an external Vec would dangle.
        let rep: Option<Retained<NSBitmapImageRep>> = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                mtm.alloc::<NSBitmapImageRep>(),
                ptr::null_mut(),
                ICON_SIZE as isize,
                ICON_SIZE as isize,
                8,
                4,
                true,
                false,
                NSCalibratedRGBColorSpace,
                (ICON_SIZE * 4) as isize,
                32,
            )
        };
        let rep = rep?;
        let pixels = icon_rgba();
        unsafe {
            let dst = rep.bitmapData();
            if dst.is_null() {
                return None;
            }
            ptr::copy_nonoverlapping(pixels.as_ptr(), dst, pixels.len());
        }
        let image: Retained<NSImage> = unsafe {
            NSImage::initWithSize(
                mtm.alloc::<NSImage>(),
                NSSize::new(ICON_SIZE as f64, ICON_SIZE as f64),
            )
        };
        unsafe {
            image.addRepresentation(&rep);
            image.setTemplate(true);
        }
        Some(image)
    }

    /// 根据文案重建菜单项。
    /// Rebuilds menu items from localized labels.
    fn rebuild_menu(menu: &NSMenu, target: &NSObject, labels: &[String], mtm: MainThreadMarker) {
        unsafe { menu.removeAllItems() };
        for (index, action) in MENU_ACTIONS.iter().enumerate() {
            if *action == MenuAction::Settings || *action == MenuAction::ToggleDockIcon {
                let sep = NSMenuItem::separatorItem(mtm);
                menu.addItem(&sep);
            }
            let label = labels.get(index).map(String::as_str).unwrap_or("IsMe");
            let title = NSString::from_str(label);
            let item: Retained<NSMenuItem> = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    mtm.alloc::<NSMenuItem>(),
                    &title,
                    Some(sel!(menuClicked:)),
                    &NSString::from_str(""),
                )
            };
            unsafe {
                item.setTarget(Some(target));
                item.setTag(action_tag(*action));
            }
            menu.addItem(&item);
        }
    }

    /// 安装或刷新状态栏图标与下拉菜单，返回错误信息。
    /// Installs or refreshes the status-bar icon and drop-down menu.
    pub fn install(labels: &[String]) -> Result<(), String> {
        let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
        let _ = MENU_CHANNEL.get_or_init(|| bounded::<MenuAction>(16));
        STATUS_ITEM.with(|slot| {
            if slot.borrow().is_some() {
                return Ok(());
            }
            let status_bar = unsafe { NSStatusBar::systemStatusBar() };
            let item = unsafe { status_bar.statusItemWithLength(-1.0) };
            let button = unsafe { item.button(mtm) }.ok_or("status item has no button")?;
            let icon = unsafe { template_icon(mtm) }.ok_or("failed to create status-bar icon")?;
            unsafe { button.setImage(Some(&icon)) };
            let menu: Retained<NSMenu> = unsafe {
                NSMenu::initWithTitle(mtm.alloc::<NSMenu>(), &NSString::from_str("IsMe"))
            };
            let target: Retained<NSObject> = unsafe { msg_send_id![target_class(), new] };
            rebuild_menu(&menu, &target, labels, mtm);
            unsafe { item.setMenu(Some(&menu)) };
            MENU.with_borrow_mut(|slot| *slot = Some(menu));
            TARGET.with_borrow_mut(|slot| *slot = Some(target));
            *slot.borrow_mut() = Some(item);
            Ok(())
        })
    }

    /// 刷新已有状态栏菜单的文案（切换语言或 Dock 开关后调用）。
    /// Refreshes labels of the installed status-bar menu.
    pub fn refresh(labels: &[String]) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        MENU.with_borrow(|menu| {
            if let Some(menu) = menu
                && TARGET.with_borrow(|target| {
                    if let Some(target) = target {
                        rebuild_menu(menu, target, labels, mtm);
                        true
                    } else {
                        false
                    }
                })
            {
                // Menu refreshed in place; no status-item recreation needed.
            }
        });
    }
}

#[cfg(target_os = "macos")]
pub use macos::{install, refresh, subscribe};

#[cfg(not(target_os = "macos"))]
mod other {
    use super::MenuAction;
    use async_channel::{Receiver, channel};

    static PLACEHOLDER: std::sync::OnceLock<Receiver<MenuAction>> = std::sync::OnceLock::new();

    /// 非 macOS 平台返回空动作流。
    /// Returns an idle action stream on non-macOS platforms.
    pub fn subscribe() -> Receiver<MenuAction> {
        PLACEHOLDER
            .get_or_init(|| bounded::<MenuAction>(16).1)
            .clone()
    }

    /// 非 macOS 平台不安装状态栏图标。
    /// No-op on non-macOS platforms.
    pub fn install(_labels: &[String]) -> Result<(), String> {
        Ok(())
    }

    /// 非 macOS 平台无需刷新菜单。
    /// No-op on non-macOS platforms.
    pub fn refresh(_labels: &[String]) {}
}

#[cfg(not(target_os = "macos"))]
pub use other::{install, refresh, subscribe};
