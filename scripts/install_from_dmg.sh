#!/bin/bash
# IsMe DMG installer: copies IsMe.app to /Applications, asks for "Cancel / Replace"
# when an installed copy or duplicate copies already exist, moves duplicates to the
# Trash and refreshes LaunchServices / Launchpad so only one IsMe icon remains.

APP_NAME="IsMe"
BUNDLE_ID="dev.isme.app"
VOLUME_DIR="$(cd "$(dirname "$0")" && pwd)"
SRC_APP="$VOLUME_DIR/$APP_NAME.app"
TARGET_APP="/Applications/$APP_NAME.app"
PLIST_BUDDY="/usr/libexec/PlistBuddy"
LSREGISTER="/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"

# Show a simple information dialog (fall back to terminal output when osascript fails).
notify() {
    /usr/bin/osascript - "$1" <<'APPLESCRIPT' >/dev/null 2>&1 || echo "$1"
on run argv
    display dialog (item 1 of argv) buttons {"好"} default button "好" with title "安装 IsMe" with icon note
end run
APPLESCRIPT
}

# Ask "取消 / 替换"; succeed only when the user explicitly chooses "替换".
confirm_replace() {
    local result
    result="$(/usr/bin/osascript - "$1" <<'APPLESCRIPT' 2>/dev/null
on run argv
    set res to display dialog (item 1 of argv) buttons {"取消", "替换"} default button "替换" cancel button "取消" with title "安装 IsMe" with icon caution
    return button returned of res
end run
APPLESCRIPT
)" || return 1
    [ "$result" = "替换" ]
}

# Ask "完成 / 打开 IsMe"; succeed only when the user chooses "打开 IsMe".
confirm_open() {
    local result
    result="$(/usr/bin/osascript - "$1" <<'APPLESCRIPT' 2>/dev/null
on run argv
    set res to display dialog (item 1 of argv) buttons {"完成", "打开 IsMe"} default button "打开 IsMe" with title "安装 IsMe" with icon note
    return button returned of res
end run
APPLESCRIPT
)" || return 1
    [ "$result" = "打开 IsMe" ]
}

# Print the bundle identifier of an app bundle (empty when unreadable).
app_bundle_id() {
    "$PLIST_BUDDY" -c "Print :CFBundleIdentifier" "$1/Contents/Info.plist" 2>/dev/null || true
}

# Print the executable name of an app bundle (empty when unreadable).
app_executable() {
    "$PLIST_BUDDY" -c "Print :CFBundleExecutable" "$1/Contents/Info.plist" 2>/dev/null || true
}

# Print the short version string of an app bundle (empty when unreadable).
app_version() {
    "$PLIST_BUDDY" -c "Print :CFBundleShortVersionString" "$1/Contents/Info.plist" 2>/dev/null || true
}

# Succeed when a path lives on the currently mounted installer volume.
is_on_volume() {
    case "$1" in
        "$VOLUME_DIR"/*) return 0 ;;
        *) return 1 ;;
    esac
}

# Install with administrator privileges and keep the old bundle as a rollback copy.
admin_install() {
    /usr/bin/osascript - "$SRC_APP" "$TARGET_APP" <<'APPLESCRIPT' >/dev/null 2>&1
on run argv
    set srcPath to item 1 of argv
    set targetPath to item 2 of argv
    set oldPath to targetPath & ".isme-old"
    set cmd to "set -e; if [ -e " & quoted form of targetPath & " ]; then /bin/mv " & quoted form of targetPath & " " & quoted form of oldPath & "; fi; if /usr/bin/ditto " & quoted form of srcPath & " " & quoted form of targetPath & "; then /bin/rm -rf " & quoted form of oldPath & "; else /bin/rm -rf " & quoted form of targetPath & "; if [ -e " & quoted form of oldPath & " ]; then /bin/mv " & quoted form of oldPath & " " & quoted form of targetPath & "; fi; exit 1; fi"
    do shell script cmd with administrator privileges
end run
APPLESCRIPT
}

if [ ! -d "$SRC_APP" ]; then
    notify "找不到安装源：$SRC_APP
请重新打开 IsMe 的 DMG 后再双击「安装 IsMe.command」。"
    exit 1
fi

DUPES=()

# Record a duplicate IsMe copy (the /Applications target or any bundle with our bundle id).
add_dupe() {
    local app="$1" existing
    [ -n "$app" ] || return 0
    [ "$app" = "$SRC_APP" ] && return 0
    is_on_volume "$app" && return 0
    [ -d "$app" ] || return 0
    if [ "$app" != "$TARGET_APP" ] \
        && [ "$(app_bundle_id "$app")" != "$BUNDLE_ID" ] \
        && [ "$(app_executable "$app")" != "isme" ]; then
        return 0
    fi
    if [ "${#DUPES[@]}" -gt 0 ]; then
        for existing in "${DUPES[@]}"; do
            [ "$existing" = "$app" ] && return 0
        done
    fi
    DUPES+=("$app")
}

# 1. Detect the /Applications target and any duplicate copies in common locations.
add_dupe "$TARGET_APP"
for dir in "/Applications" "$HOME/Applications" "$HOME/Downloads" "$HOME/Desktop"; do
    [ -d "$dir" ] || continue
    while IFS= read -r app; do
        add_dupe "$app"
    done < <(/usr/bin/find "$dir" -maxdepth 3 -name '*.app' -type d -prune -print 2>/dev/null)
done
if [ -x /usr/bin/mdfind ]; then
    while IFS= read -r app; do
        case "$app" in
            *.app) add_dupe "$app" ;;
        esac
    done < <(/usr/bin/mdfind "kMDItemCFBundleIdentifier == '$BUNDLE_ID'" 2>/dev/null)
fi

SRC_VERSION="$(app_version "$SRC_APP")"
[ -n "$SRC_VERSION" ] || SRC_VERSION="未知版本"
INSTALLED_VERSION="$(app_version "$TARGET_APP")"

# 2. Ask before replacing an existing installation or cleaning duplicate copies.
MODE="fresh"
if [ "${#DUPES[@]}" -gt 0 ]; then
    if [ -d "$TARGET_APP" ]; then
        MSG="检测到已安装的 IsMe"
        [ -n "$INSTALLED_VERSION" ] && MSG="$MSG（版本 $INSTALLED_VERSION）"
        MSG="$MSG，当前安装包版本为 $SRC_VERSION。"
    else
        MSG="检测到其它位置已有 IsMe 副本，当前安装包版本为 $SRC_VERSION。"
    fi
    MSG="$MSG

点击「替换」将把当前版本安装到 /Applications/IsMe.app，并把以下重复副本移到废纸篓：
"
    for app in "${DUPES[@]}"; do
        MSG="$MSG
• $app"
    done
    MSG="$MSG

IsMe 的配置与数据不会受影响。"
    if ! confirm_replace "$MSG"; then
        exit 0
    fi
    MODE="replace"
fi

# 3. Quit any running IsMe instance so the bundle can be replaced safely.
if /usr/bin/pgrep -x isme >/dev/null 2>&1; then
    /usr/bin/osascript -e "tell application id \"$BUNDLE_ID\" to quit" >/dev/null 2>&1 || true
    /bin/sleep 1
    /usr/bin/pkill -x isme >/dev/null 2>&1 || true
    /bin/sleep 1
fi

# 4. Keep the old /Applications copy as a rollback backup when possible.
BACKUP_DIR=""
BACKUP_APP=""
if [ "$MODE" = "replace" ] && [ -d "$TARGET_APP" ]; then
    BACKUP_DIR="$(/usr/bin/mktemp -d "${TMPDIR:-/tmp}/isme-install.XXXXXX")"
    BACKUP_APP="$BACKUP_DIR/IsMe.app"
    if /bin/mv "$TARGET_APP" "$BACKUP_APP" 2>/dev/null; then
        [ -f "$LSREGISTER" ] && "$LSREGISTER" -u "$TARGET_APP" >/dev/null 2>&1 || true
    fi
fi

# 5. Copy the new app into /Applications (prompt for an administrator password on failure).
INSTALLED=0
if [ ! -e "$TARGET_APP" ] && /usr/bin/ditto "$SRC_APP" "$TARGET_APP" 2>/dev/null; then
    INSTALLED=1
elif admin_install; then
    INSTALLED=1
fi

# 6. Verify the installed bundle and roll back when copying failed.
if [ "$INSTALLED" -ne 1 ] || [ "$(app_bundle_id "$TARGET_APP")" != "$BUNDLE_ID" ]; then
    if [ -n "$BACKUP_APP" ] && [ -d "$BACKUP_APP" ] && [ ! -e "$TARGET_APP" ]; then
        /bin/mv "$BACKUP_APP" "$TARGET_APP" 2>/dev/null || true
    fi
    [ -n "$BACKUP_DIR" ] && /bin/rm -rf "$BACKUP_DIR"
    notify "安装 IsMe 失败。请重试，或手动把 DMG 中的 IsMe.app 拖入「应用程序」并在提示时选择「替换」。"
    exit 1
fi

# 7. Move duplicate copies (other than /Applications/IsMe.app) to the Trash.
if [ "$MODE" = "replace" ]; then
    for app in "${DUPES[@]}"; do
        [ "$app" = "$TARGET_APP" ] && continue
        [ -e "$app" ] || continue
        trash="$HOME/.Trash/$(basename "$app" .app)-$(/bin/date +%Y%m%d%H%M%S).app"
        if /bin/mv "$app" "$trash" 2>/dev/null; then
            [ -f "$LSREGISTER" ] && "$LSREGISTER" -u "$app" >/dev/null 2>&1 || true
        else
            /usr/bin/osascript - "$app" <<'APPLESCRIPT' >/dev/null 2>&1 || true
on run argv
    tell application "Finder" to delete POSIX file (item 1 of argv)
end run
APPLESCRIPT
        fi
    done
fi
[ -n "$BACKUP_DIR" ] && /bin/rm -rf "$BACKUP_DIR"

# 8. Clear quarantine, register the installed bundle and refresh Launchpad so one icon remains.
/usr/bin/xattr -dr com.apple.quarantine "$TARGET_APP" >/dev/null 2>&1 || true
[ -f "$LSREGISTER" ] && "$LSREGISTER" -f "$TARGET_APP" >/dev/null 2>&1 || true
/usr/bin/killall Dock >/dev/null 2>&1 || true

# 9. Report success and offer to open the freshly installed app.
DONE_MSG="已安装 IsMe $SRC_VERSION 到 /Applications/IsMe.app。"
if [ "$MODE" = "replace" ]; then
    DONE_MSG="$DONE_MSG
旧版本已替换，重复副本已移到废纸篓，启动台缓存已刷新。"
else
    DONE_MSG="$DONE_MSG
启动台缓存已刷新。可在访达侧栏推出 IsMe 磁盘映像。"
fi
if confirm_open "$DONE_MSG"; then
    /usr/bin/open "$TARGET_APP"
fi
