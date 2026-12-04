#!/bin/zsh
# Puts a Litor.app in /Applications that runs this checkout.
#
# The app holds no copy of Litor. Each launch builds the checkout it was
# installed from (`cargo build --release`, which takes a second when nothing
# changed) and starts what that build made, so code that lands here is what
# opens next time. While a real build runs, a notification says so; if it
# fails, the last build that worked is started instead and the log is kept.
#
# The build is signed with a certificate of its own, made once on this Mac
# and kept in the login keychain. macOS remembers "Always Allow" for the
# Documents folder and the keychain by who signed a program, and an unsigned
# program is a stranger after every build, so it asked every time. Signed
# with the same certificate each time, it is the same program to macOS.
#
# For this machine only: the app names this folder by path. Run it again
# after moving the checkout. To remove: delete the app (and, if you like,
# the "Litor Local" certificate in Keychain Access).
set -euo pipefail

repo=${0:A:h:h}
app=${LITOR_APP:-/Applications/Litor.app}
identity="Litor Local"
keychain="$HOME/Library/Keychains/login.keychain-db"

# Makes the signing certificate once. Importing it needs nothing from you; the
# trust that lets codesign use it asks for your Mac password (a system dialog).
ensure_identity() {
  if security find-identity -p codesigning 2>/dev/null | grep -q "\"$identity\""; then
    return 0
  fi
  local work
  work=$(mktemp -d)
  cat > "$work/cert.cnf" <<CNF
[req]
distinguished_name = dn
x509_extensions = ext
prompt = no
[dn]
CN = $identity
[ext]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
CNF
  openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -config "$work/cert.cnf" \
    -keyout "$work/key.pem" -out "$work/cert.pem" >/dev/null 2>&1
  openssl pkcs12 -export -inkey "$work/key.pem" -in "$work/cert.pem" \
    -out "$work/id.p12" -passout pass:litor >/dev/null 2>&1
  security import "$work/id.p12" -k "$keychain" -P litor -T /usr/bin/codesign >/dev/null
  print "Trusting the \"$identity\" certificate for signing code; macOS asks for your password."
  if ! security add-trusted-cert -r trustRoot -p codeSign -k "$keychain" "$work/cert.pem"; then
    print "Could not trust it. Open Keychain Access, find \"$identity\", Get Info, Trust, Code Signing: Always Trust."
  fi
  rm -rf "$work"
}

ensure_identity || print "No signing certificate; the app will still run, but macOS will ask again after each build."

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
  <!-- litor://lefa/open?... from LEFA's pages: macOS opens it in this app,
       running or not, as a GetURL Apple Event (apps/desktop/src/macos/url.rs).
       Needs `lsregister -f` below to be noticed at once. -->
  <key>CFBundleURLTypes</key>
  <array>
    <dict>
      <key>CFBundleURLName</key><string>Litor link</string>
      <key>CFBundleURLSchemes</key>
      <array><string>litor</string></array>
      <key>CFBundleTypeRole</key><string>Viewer</string>
    </dict>
  </array>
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

# Signed by the same certificate every time, so macOS keeps what it was told
# ("Always Allow" for the keychain, the Documents folder). Unsigned still runs.
sign() {
  codesign --force --sign "Litor Local" --identifier org.lefa.litor.local "$binary" >>"$log" 2>&1 || true
}

if wait $build; then
  sign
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
# Let Launch Services see the new or changed app straight away: its
# `litor://` scheme (CFBundleURLTypes above) is only known to the system once
# it has read the bundle. The launcher ends in `exec "$binary"`, so the
# process Launch Services started is the one that becomes Litor, and the
# GetURL event it was sent reaches it (apps/desktop/src/macos/url.rs).
lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
"$lsregister" -f "$app" >/dev/null 2>&1 || true

print "Installed $app"
print "It builds and opens $repo on every launch."
print "litor://lefa/open?... links from LEFA open in it. Try: open \"litor://lefa/open?project=<uuid>&revision=1\""
print "(The first one after a code change waits for the build, so it can take a minute.)"
