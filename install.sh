#!/bin/sh
# Builds BrewShop and installs it as /Applications/BrewShop.app plus the LaunchAgent that runs `--notify`.
# Everything that can fail (build, signing, checks, backup) happens BEFORE the existing install is touched; once it is
# replaced, any failure (e.g. launchctl bootstrap) restores the previous app and agent automatically.
# A verified backup of the previous install is kept in ~/BrewShop-backup-<date>. Remove everything with:
#   launchctl bootout gui/$(id -u)/com.jaki.brewshop.notify; rm ~/Library/LaunchAgents/com.jaki.brewshop.notify.plist; rm -rf /Applications/BrewShop.app
set -eu
cd "$(dirname "$0")"

LABEL=com.jaki.brewshop.notify
# BREWSHOP_APPS_DIR=<dir>: install there instead of /Applications (only the tests use it, never the real folder)
APPS="${BREWSHOP_APPS_DIR:-/Applications}"
APP="$APPS/BrewShop.app"
LEGACY="$HOME/Applications/BrewShop.app" # where earlier versions installed
AGENT="$HOME/Library/LaunchAgents/$LABEL.plist"
DOMAIN="gui/$(id -u)"
STAGE=""
BACKUP=""
STATE=prepare # prepare: nothing changed yet; swapping: rollback is needed on failure; done
MOVED_OLD=0
PLACED_NEW=0
LOADED=0

rollback() {
  rc=$?
  trap - EXIT
  if [ -n "$STAGE" ]; then rm -rf "$STAGE"; fi
  if [ "$STATE" = swapping ]; then
    echo "ERRORE: installazione annullata, ripristino la versione precedente..." >&2
    launchctl bootout "$DOMAIN/$LABEL" 2>/dev/null || true
    if [ "$PLACED_NEW" = 1 ]; then rm -rf "$APP"; fi
    if [ "$MOVED_OLD" = 1 ]; then mv "$APP.old" "$APP"; fi
    rm -f "$AGENT.new"
    if [ -n "$BACKUP" ] && [ -f "$BACKUP/$LABEL.plist" ]; then cp "$BACKUP/$LABEL.plist" "$AGENT"; else rm -f "$AGENT"; fi
    if [ "$LOADED" = 1 ]; then
      launchctl bootstrap "$DOMAIN" "$AGENT" || echo "ATTENZIONE: agente non ricaricato, esegui: launchctl bootstrap $DOMAIN \"$AGENT\"" >&2
    fi
    echo "Ripristino completato (backup in ${BACKUP:-nessuno: prima installazione})." >&2
  elif [ "$rc" -ne 0 ]; then
    echo "Installazione interrotta: l'installazione esistente non è stata modificata." >&2
  fi
  exit "$rc"
}
trap rollback EXIT

# BREWSHOP_BIN=<file>: bundle this binary instead of building one (the release workflow passes a universal binary)
BIN="${BREWSHOP_BIN:-}"
if [ -z "$BIN" ]; then
  cargo build --release
  BIN=target/release/brewshop
fi
# the version lives in Cargo.toml only
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml 2>/dev/null | head -1)
VERSION="${VERSION:-0.0.0}"
# BREWSHOP_BUNDLE_ONLY=<dir>: build, sign and verify <dir>/BrewShop.app and stop: nothing is installed, launchd is not touched
BUNDLE_ONLY="${BREWSHOP_BUNDLE_ONLY:-}"

# keep the background check as Settings left it: a reinstall must not turn it back on, nor reset its interval
INTERVAL=21600
WANT_AGENT=1
if [ -f "$AGENT" ]; then
  I=$(plutil -extract StartInterval raw -o - "$AGENT" 2>/dev/null || true)
  case "$I" in '' | *[!0-9]*) ;; *) INTERVAL=$I ;; esac
elif [ -d "$APP" ] || [ -d "$LEGACY" ]; then
  WANT_AGENT=0 # turned off in Settings (`agent::set(None)` deletes the plist); only a first install creates it
fi

# a background check (--notify) lasts seconds and runs every 15 min or more: wait up to 60 s for it instead of failing
n=0
while [ -z "$BUNDLE_ONLY" ] && [ "$n" -lt 60 ] && pgrep -f "($APP|$LEGACY)/Contents/MacOS/brewshop --notify" >/dev/null 2>&1; do
  sleep 1
  n=$((n + 1))
done
# never replace an app that is running, nor the legacy copy (also a --notify run that outlasted the wait)
if [ -z "$BUNDLE_ONLY" ] && { pgrep -f "$APP/Contents/MacOS/brewshop" || pgrep -f "$LEGACY/Contents/MacOS/brewshop"; } >/dev/null 2>&1; then
  echo "BrewShop è in esecuzione: chiudilo (o attendi la fine di --notify) e riprova." >&2
  exit 1
fi

# 1. build the new bundle in a staging directory on the same filesystem
if [ -n "$BUNDLE_ONLY" ]; then
  mkdir -p "$BUNDLE_ONLY"
  STAGE=$(mktemp -d "$BUNDLE_ONLY/.BrewShop-stage.XXXXXX")
else
  mkdir -p "$APPS" "$HOME/Library/LaunchAgents"
  STAGE=$(mktemp -d "$APPS/.BrewShop-stage.XXXXXX")
fi
NEW="$STAGE/BrewShop.app"
mkdir -p "$NEW/Contents/MacOS" "$NEW/Contents/Resources"
cp "$BIN" "$NEW/Contents/MacOS/brewshop"
# the copy must match the build; codesign then rewrites the binary (embedded signature), so compare before signing
cmp -s "$BIN" "$NEW/Contents/MacOS/brewshop"
cat > "$NEW/Contents/Resources/askpass.sh" <<'ASK'
#!/bin/sh
# same language as the app: its saved choice, otherwise Italian only on an Italian Mac
L=$(cat "$HOME/Library/Application Support/BrewShop/lang" 2>/dev/null || defaults read -g AppleLanguages 2>/dev/null | sed -n '2s/[^a-z]*\([a-z]*\).*/\1/p')
if [ "$L" = it ]; then MSG="BrewShop: serve la password di amministratore"; NO="Annulla"; else MSG="BrewShop needs the administrator password"; NO="Cancel"; fi
osascript -e "display dialog \"$MSG\" default answer \"\" with hidden answer with title \"BrewShop\" buttons {\"$NO\",\"OK\"} default button \"OK\"" -e 'text returned of result'
ASK
chmod +x "$NEW/Contents/Resources/askpass.sh"
cp icon.icns "$NEW/Contents/Resources/icon.icns"
cat > "$NEW/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>BrewShop</string>
<key>CFBundleDisplayName</key><string>BrewShop</string>
<key>CFBundleIdentifier</key><string>com.jaki.brewshop</string>
<key>CFBundleExecutable</key><string>brewshop</string>
<key>CFBundleIconFile</key><string>icon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>$VERSION</string>
<key>CFBundleShortVersionString</key><string>$VERSION</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
# Background check (every $INTERVAL s, 6 h by default, and at login): brew update, then a notification if something is outdated.
cat > "$STAGE/agent.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>$LABEL</string>
<key>ProgramArguments</key><array><string>$APP/Contents/MacOS/brewshop</string><string>--notify</string></array>
<key>RunAtLoad</key><true/>
<key>StartInterval</key><integer>$INTERVAL</integer>
</dict></plist>
PLIST

# 2. signature (ties notifications to the bundle); any failure stops the install. macOS ties Full Disk Access to it:
# ad-hoc (`-`) changes at every build, a certificate from `security find-identity -v -p codesigning` keeps the grant
SIGN_ID="${BREWSHOP_SIGN_ID:-$(git config --get brewshop.signid || true)}"
codesign --force --deep -s "${SIGN_ID:--}" "$NEW"
codesign --verify --deep --strict "$NEW"
plutil -lint "$NEW/Contents/Info.plist" "$STAGE/agent.plist" >/dev/null
test -x "$NEW/Contents/MacOS/brewshop"

if [ -n "$BUNDLE_ONLY" ]; then
  rm -rf "$BUNDLE_ONLY/BrewShop.app"
  mv "$NEW" "$BUNDLE_ONLY/BrewShop.app"
  echo "Bundle pronto: $BUNDLE_ONLY/BrewShop.app ($VERSION)"
  exit 0
fi

# 3. verified backup of what is installed now
if [ -d "$APP" ] || [ -f "$AGENT" ]; then
  # .noindex keeps the backup app out of Spotlight/Launchpad
  BACKUP="$HOME/BrewShop-backup-$(date +%Y%m%d-%H%M%S).noindex"
  mkdir "$BACKUP"
  if [ -d "$APP" ]; then
    cp -Rp "$APP" "$BACKUP/BrewShop.app"
    codesign --verify --deep --strict "$BACKUP/BrewShop.app"
    diff -rq "$APP" "$BACKUP/BrewShop.app"
  fi
  if [ -f "$AGENT" ]; then
    cp -p "$AGENT" "$BACKUP/$LABEL.plist"
    cmp -s "$AGENT" "$BACKUP/$LABEL.plist"
  fi
  echo "Backup verificato in $BACKUP"
fi

# 4. replace; from here on a failure rolls back
if launchctl print "$DOMAIN/$LABEL" >/dev/null 2>&1; then LOADED=1; fi
STATE=swapping
launchctl bootout "$DOMAIN/$LABEL" 2>/dev/null || true
if [ -d "$APP" ]; then
  mv "$APP" "$APP.old"
  MOVED_OLD=1
fi
mv "$NEW" "$APP"
PLACED_NEW=1
codesign --verify --deep --strict "$APP"
if [ "$WANT_AGENT" = 1 ]; then
  cp "$STAGE/agent.plist" "$AGENT.new"
  mv -f "$AGENT.new" "$AGENT"
  launchctl bootstrap "$DOMAIN" "$AGENT"
  launchctl print "$DOMAIN/$LABEL" >/dev/null
fi

STATE=done
rm -rf "$APP.old"
# keep only the latest backup
for old in "$HOME"/BrewShop-backup-*; do
  if [ -d "$old" ] && [ "$old" != "$BACKUP" ]; then rm -rf "$old"; fi
done
echo "Installata in $APP"
# a single copy: drop the one earlier versions put in ~/Applications
if [ -d "$LEGACY" ] && [ "$LEGACY" != "$APP" ]; then
  rm -rf "$LEGACY"
  echo "Rimossa la copia doppia in $LEGACY"
fi

# DMG in sync with the installed app (drag-to-Applications layout), only when BREWSHOP_DMG_DIR names an existing
# folder. The app is already installed here: a DMG failure is a warning, never a failed install.
DMG_DIR="${BREWSHOP_DMG_DIR:-}"
make_dmg() {
  DMG_SRC=$(mktemp -d) || return 1
  OUT="$DMG_SRC.dmg" # built and verified aside: a failure leaves the previous DMG in place
  cp -R "$APP" "$DMG_SRC/" &&
    ln -s /Applications "$DMG_SRC/Applications" &&
    # `hdiutil create` is deprecated on recent macOS in favour of `diskutil image`; older systems only have hdiutil
    if diskutil image >/dev/null 2>&1; then
      diskutil image create from --format UDZO --volumeName BrewShop "$DMG_SRC" "$OUT" >/dev/null
    else
      hdiutil create -volname BrewShop -srcfolder "$DMG_SRC" -format UDZO "$OUT" >/dev/null
    fi &&
    hdiutil verify "$OUT" >/dev/null &&
    mv -f "$OUT" "$DMG_DIR/BrewShop.dmg"
  r=$?
  rm -rf "$DMG_SRC" "$OUT"
  return $r
}
if [ -d "$DMG_DIR" ]; then
  if make_dmg; then echo "DMG aggiornato: $DMG_DIR/BrewShop.dmg"; else echo "ATTENZIONE: app installata, ma il DMG non è stato creato." >&2; fi
fi
if [ -n "$BACKUP" ]; then echo "Per tornare indietro: chiudi BrewShop, elimina $APP e copia al suo posto $BACKUP/BrewShop.app"; fi
