#!/bin/zsh
# Puts a Litor.app in ~/Applications that runs this checkout.
#
# The app holds no copy of Litor. Each launch builds the checkout it was
# installed from (`cargo build --release`, which takes a second when nothing
# changed) and starts what that build made, so code that lands here is what
# opens next time. While a real build runs, a notification says so; if it
# fails, the last build that worked is started instead and the log is kept.
#
# For this machine only: the app is not signed and names this folder by path.
# Run it again after moving the checkout. To remove: delete the app.
set -euo pipefail

repo=${0:A:h:h}
app=${LITOR_APP:-$HOME/Applications/Litor.app}

mkdir -p "$app/Contents/MacOS"

cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Litor</string>
  <key>CFBundleDisplayName</key><string>Litor</string>
  <key>CFBundleIdentifier</key><string>org.lefa.litor.local</string>
  <key>CFBundleExecutable</key><string>litor-launch</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>dev</string>
  <key>CFBundleVersion</key><string>dev</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

cat > "$app/Contents/MacOS/litor-launch" <<LAUNCH
#!/bin/zsh
# Written by scripts/install-local.sh. Builds and starts the checkout below.
repo=${(q)repo}
LAUNCH

cat >> "$app/Contents/MacOS/litor-launch" <<'LAUNCH'
# An app started from the Dock gets no shell profile, so cargo is looked for
# where rustup and Homebrew put it.
export PATH="$HOME/.cargo/bin:/opt/homebrew/opt/rustup/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
if [[ -z ${LITOR_LDRAW_PATH:-} && -d $HOME/ldraw ]]; then
  export LITOR_LDRAW_PATH=$HOME/ldraw
fi

logs="$HOME/Library/Logs/Litor"
mkdir -p "$logs"
log="$logs/build.log"
binary="$repo/target/release/litor"

notify() {
  osascript -e "display notification \"$1\" with title \"Litor\"" >/dev/null 2>&1 || true
}

cd "$repo" || { osascript -e "display alert \"Litor\" message \"The checkout is gone: $repo\"" >/dev/null 2>&1; exit 1; }

cargo build --release -p litor-desktop >"$log" 2>&1 &
build=$!
# Only a build that takes a while is worth a notification.
for _ in 1 2 3 4; do
  sleep 0.5
  kill -0 $build 2>/dev/null || break
done
if kill -0 $build 2>/dev/null; then
  notify "Building the latest code…"
fi

if wait $build; then
  exec "$binary"
fi

if [[ -x $binary ]]; then
  notify "The build failed · opening the last version that built. Log: $log"
  exec "$binary"
fi
osascript -e "display alert \"Litor could not be built\" message \"See $log\"" >/dev/null 2>&1
exit 1
LAUNCH

chmod +x "$app/Contents/MacOS/litor-launch"
# Let Launch Services see the new or changed app straight away.
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$app" >/dev/null 2>&1 || true

print "Installed $app"
print "It builds and opens $repo on every launch."
