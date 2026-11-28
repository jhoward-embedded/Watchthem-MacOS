# WatchThem (macOS)

A small macOS desktop app that displays a website in WKWebView. It is the macOS
counterpart of `WatchThem-Windows`: same window, same keys, same site, with the
Windows-only WebView2 code replaced by Apple's WebKit.

## Configure

In `src/main.rs`, change `START_URL` to your website's full URL, for example
`https://www.your-site.com`. The app blocks off-site top-level redirects and
script-driven navigation, while allowing same-site navigation and deliberate
user clicks on external links. It also denies all requests to open a popup
window.

Iframe URLs are not hardcoded. WKWebView reports iframe requests through a
separate loading path, so changing embed URLs continues to load normally.

This is redirect and popup protection, not a general-purpose ad blocker; ads
that remain inside the page may still appear.

## Requirements

- macOS 11+ (Apple Silicon or Intel)
- Rust toolchain (`rustup`) — <https://rustup.rs>

No extra runtime is needed: WKWebView ships with macOS.

## Run

```sh
cargo run --release
```

The app starts borderless and fullscreen. The window icon is loaded from the
site's favicon: declared `<link rel="icon">` URLs first, then `/favicon.ico`,
`/favicon.png`, and `/apple-touch-icon.png`. If the page loads a favicon later,
the app also picks it up from the running page.

Keys:

- `F11` toggles fullscreen. Windowed mode restores the title bar.
- `Esc` exits the app.

To start windowed instead, remove `.with_decorations(false)` and
`.with_fullscreen(Some(Fullscreen::Borderless(None)))` from `WindowBuilder`.

## Build a `.app` bundle

On a Mac, run the release script. It builds both Intel and Apple Silicon
binaries, combines them with `lipo`, and assembles a universal `.app`:

```sh
bash scripts/build-release.sh
open build/macos/WatchThem.app
```

Output: `WatchThem-macOS-universal.zip` in the project root. The bundle icon
comes from `assets/icon.icns` and its metadata from `assets/Info.plist`. The
plain single-architecture binary is `target/release/watchthem_macos`.

If macOS blocks the app, run `xattr -dr com.apple.quarantine WatchThem.app` or
right-click → Open. Code signing and notarization are not configured here.

## Build with GitHub Actions

Push this folder as a GitHub repository and the included workflow builds the
same universal zip on a macOS runner:

- **Manual:** Actions → **Build macOS release** → **Run workflow**.
- **Release:** push a tag like `v0.1.0`; the zip is attached to a GitHub Release.

The finished zip is also available as a workflow artifact. You do not need a
Mac locally for either option.

## macOS notes

- WebKit manages its own cache and cookies; there is no WebView2 user-data
  directory to configure like on Windows.
- WKWebView's navigation callback exposes the URL only, not whether the
  navigation was a click or a redirect. Clicked external links are signalled by
  an injected script and loaded through a one-shot approval, so redirects and
  script-driven jumps stay blocked. External form submissions are not covered
  by the click handler.
- `set_decorations` is not fully supported by macOS; `F11` still toggles
  fullscreen reliably.

## Tests

Run the host allowlist tests with:

```sh
cargo test
```
