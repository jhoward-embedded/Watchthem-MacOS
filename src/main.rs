use std::sync::{Arc, Mutex};
use std::time::Duration;

use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::{Fullscreen, Icon, WindowBuilder},
};
use url::Url;
use wry::{NewWindowResponse, WebViewBuilder};

const START_URL: &str = "https://watchthem.ct.ws/";

// The fallback window icon is a PNG here; macOS bundles use assets/icon.icns.
const FALLBACK_ICON: &[u8] = include_bytes!("../assets/favicon-32.png");

const SHORTCUT_SCRIPT: &str = r#"
document.addEventListener('keydown', function (event) {
    if (event.key === 'Escape') {
        event.preventDefault();
        window.ipc.postMessage('escape');
    } else if (event.key === 'F11') {
        event.preventDefault();
        window.ipc.postMessage('toggle-fullscreen');
    }
}, true);

(function () {
    var allowedHost = '__ALLOWED_HOST__'.toLowerCase();

    function isSameSite(url) {
        var host = url.hostname.toLowerCase();
        return host === allowedHost || host.endsWith('.' + allowedHost);
    }

    // WKWebView's navigation delegate does not tell us whether a navigation
    // came from a click. Handle deliberate clicks here so off-site links still
    // work while redirects and script-driven jumps stay blocked.
    document.addEventListener('click', function (event) {
        var target = event.target;
        if (!target || !target.closest) {
            return;
        }
        var anchor = target.closest('a[href]');
        if (!anchor) {
            return;
        }
        var url;
        try {
            url = new URL(anchor.href, location.href);
        } catch (error) {
            return;
        }
        if (url.protocol !== 'http:' && url.protocol !== 'https:') {
            event.preventDefault();
            return;
        }
        if (isSameSite(url)) {
            return;
        }
        event.preventDefault();
        window.ipc.postMessage('external:' + url.href);
    }, true);

    function sendFavicon() {
        var link = document.querySelector(
            'link[rel~="icon"], link[rel="shortcut icon"], link[rel="apple-touch-icon"]'
        );
        if (!link || !link.href) {
            return;
        }
        var img = new Image();
        img.crossOrigin = 'anonymous';
        img.onload = function () {
            try {
                var canvas = document.createElement('canvas');
                canvas.width = img.naturalWidth || 32;
                canvas.height = img.naturalHeight || 32;
                canvas.getContext('2d').drawImage(img, 0, 0, canvas.width, canvas.height);
                var data = canvas.toDataURL('image/png');
                if (data.indexOf('data:image/png;base64,') === 0) {
                    window.ipc.postMessage('favicon:' + data.slice(22));
                }
            } catch (error) {
                // Cross-origin icons without CORS taint the canvas; keep the current icon.
            }
        };
        img.src = link.href;
    }
    if (document.readyState === 'loading') {
        document.addEventListener('DOMContentLoaded', sendFavicon);
    } else {
        sendFavicon();
    }
    window.addEventListener('load', sendFavicon);
})();
"#;

#[derive(Debug, Clone)]
enum UserEvent {
    Escape,
    ToggleFullscreen,
    Favicon(String),
    OpenExternal(String),
}

fn icon_from_bytes(bytes: &[u8]) -> Option<Icon> {
    let image = image::load_from_memory(bytes).ok()?;
    let rgba = image.to_rgba8();
    let (width, height) = rgba.dimensions();
    Icon::from_rgba(rgba.into_raw(), width, height).ok()
}

fn icon_from_png_base64(data: &str) -> Option<Icon> {
    use base64::Engine;

    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    icon_from_bytes(&bytes)
}

fn icon_urls_from_html(html: &str, base: &Url) -> Vec<Url> {
    let Ok(link_re) = regex::Regex::new(r"(?is)<link\b[^>]*>") else {
        return Vec::new();
    };
    let Ok(rel_re) = regex::Regex::new(r#"(?is)\brel\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#) else {
        return Vec::new();
    };
    let Ok(href_re) = regex::Regex::new(r#"(?is)\bhref\s*=\s*["']([^"']+)["']"#) else {
        return Vec::new();
    };

    let mut urls = Vec::new();
    for link in link_re.find_iter(html) {
        let tag = link.as_str();
        let Some(rel) = rel_re.captures(tag).and_then(|captures| {
            (1..=3)
                .filter_map(|index| captures.get(index))
                .next()
                .map(|value| value.as_str().to_ascii_lowercase())
        }) else {
            continue;
        };
        if !rel
            .split_whitespace()
            .any(|part| part.contains("icon"))
        {
            continue;
        }
        let Some(href) = href_re
            .captures(tag)
            .and_then(|captures| captures.get(1))
        else {
            continue;
        };
        if let Ok(url) = base.join(href.as_str()) {
            if matches!(url.scheme(), "http" | "https") {
                urls.push(url);
            }
        }
    }
    urls
}

fn fetch_favicon(start_url: &str) -> Option<Icon> {
    let base = Url::parse(start_url).ok()?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(6)))
        .build()
        .into();

    let mut candidates = Vec::new();

    if let Ok(mut response) = agent.get(base.as_str()).call() {
        if let Ok(bytes) = response.body_mut().read_to_vec() {
            let head = &bytes[..bytes.len().min(512 * 1024)];
            let html = String::from_utf8_lossy(head);
            candidates.extend(icon_urls_from_html(&html, &base));
        }
    }

    for path in ["/favicon.ico", "/favicon.png", "/apple-touch-icon.png"] {
        if let Ok(url) = base.join(path) {
            candidates.push(url);
        }
    }

    for url in candidates {
        let Ok(mut response) = agent.get(url.as_str()).call() else {
            continue;
        };
        if !response.status().is_success() {
            continue;
        }
        let Ok(bytes) = response.body_mut().read_to_vec() else {
            continue;
        };
        let Ok(image) = image::load_from_memory(&bytes) else {
            continue;
        };
        let rgba = image.to_rgba8();
        let (width, height) = rgba.dimensions();
        if let Ok(icon) = Icon::from_rgba(rgba.into_raw(), width, height) {
            return Some(icon);
        }
    }

    None
}

fn is_same_site(candidate: &str, allowed_host: &str) -> bool {
    let Ok(url) = Url::parse(candidate) else {
        return false;
    };

    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }

    let Some(host) = url.host_str() else {
        return false;
    };

    host == allowed_host
        || host
            .strip_suffix(allowed_host)
            .is_some_and(|prefix| prefix.ends_with('.'))
}

fn normalized_url(candidate: &str) -> Option<String> {
    let url = Url::parse(candidate).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    Some(url.to_string())
}

fn should_allow_navigation(candidate: &str, allowed_host: &str, approved: Option<&str>) -> bool {
    let Some(normalized) = normalized_url(candidate) else {
        return false;
    };

    if is_same_site(&normalized, allowed_host) {
        return true;
    }

    // Off-site navigation is only permitted for a URL the page just clicked.
    approved == Some(normalized.as_str())
}

fn main() -> wry::Result<()> {
    let initial_url = Url::parse(START_URL).expect("START_URL must be a valid URL");
    let allowed_host = initial_url
        .host_str()
        .filter(|_| matches!(initial_url.scheme(), "http" | "https"))
        .expect("START_URL must use HTTP or HTTPS and include a host")
        .to_owned();
    let init_script = SHORTCUT_SCRIPT.replace("__ALLOWED_HOST__", &allowed_host);

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let mut window_builder = WindowBuilder::new()
        .with_title("WatchThem")
        .with_inner_size(LogicalSize::new(1280.0, 800.0))
        .with_decorations(false)
        .with_fullscreen(Some(Fullscreen::Borderless(None)));

    if let Some(icon) = fetch_favicon(START_URL).or_else(|| icon_from_bytes(FALLBACK_ICON)) {
        window_builder = window_builder.with_window_icon(Some(icon));
    }

    let window = window_builder
        .build(&event_loop)
        .expect("failed to create the application window");

    // A one-shot pass for the external URL of a deliberate click. WKWebView's
    // navigation callback only sees the URL, so the click is signalled from
    // JavaScript and the matching navigation is allowed here.
    let approved_external = Arc::new(Mutex::new(None::<String>));
    let navigation_approval = approved_external.clone();
    let loop_approval = approved_external.clone();

    let webview = WebViewBuilder::new()
        .with_url(START_URL)
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_initialization_script(&init_script)
        .with_navigation_handler(move |candidate| {
            let Some(normalized) = normalized_url(&candidate) else {
                return false;
            };

            let allowed = {
                let guard = match navigation_approval.lock() {
                    Ok(guard) => guard,
                    Err(_) => return false,
                };
                should_allow_navigation(&normalized, &allowed_host, guard.as_deref())
            };

            if allowed && !is_same_site(&normalized, &allowed_host) {
                if let Ok(mut guard) = navigation_approval.lock() {
                    guard.take();
                }
            }

            allowed
        })
        .with_ipc_handler(move |request: wry::http::Request<String>| {
            let message = request.body();
            match message.as_str() {
                "escape" => {
                    let _ = proxy.send_event(UserEvent::Escape);
                }
                "toggle-fullscreen" => {
                    let _ = proxy.send_event(UserEvent::ToggleFullscreen);
                }
                _ => {
                    if let Some(data) = message.strip_prefix("favicon:") {
                        let _ = proxy.send_event(UserEvent::Favicon(data.to_owned()));
                    } else if let Some(url) = message.strip_prefix("external:") {
                        let _ = proxy.send_event(UserEvent::OpenExternal(url.to_owned()));
                    }
                }
            }
        })
        .build(&window)?;

    // WKWebView does not offer a WebView2-style NavigationStarting event with
    // redirect/click flags. Same-site navigation and iframe URL changes work
    // normally; only top-level off-site navigation is gated above.
    let mut is_fullscreen = true;
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        let _ = &webview;

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            }
            | Event::UserEvent(UserEvent::Escape) => {
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(UserEvent::ToggleFullscreen) => {
                is_fullscreen = !is_fullscreen;
                window.set_decorations(!is_fullscreen);
                window.set_fullscreen(if is_fullscreen {
                    Some(Fullscreen::Borderless(None))
                } else {
                    None
                });
            }
            Event::UserEvent(UserEvent::Favicon(data)) => {
                if let Some(icon) = icon_from_png_base64(&data) {
                    window.set_window_icon(Some(icon));
                }
            }
            Event::UserEvent(UserEvent::OpenExternal(url)) => {
                if let Some(normalized) = normalized_url(&url) {
                    if let Ok(mut guard) = loop_approval.lock() {
                        *guard = Some(normalized.clone());
                    }
                    let _ = webview.load_url(&normalized);
                }
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{
        icon_from_bytes, icon_urls_from_html, should_allow_navigation, FALLBACK_ICON,
    };
    use url::Url;

    #[test]
    fn allows_same_site_navigation_and_subdomains() {
        assert!(should_allow_navigation(
            "https://watchthem.ct.ws/page",
            "watchthem.ct.ws",
            None
        ));
        assert!(should_allow_navigation(
            "https://media.watchthem.ct.ws/embed/1",
            "watchthem.ct.ws",
            None
        ));
    }

    #[test]
    fn blocks_off_site_navigation_without_a_click() {
        assert!(!should_allow_navigation(
            "https://ads.example/redirect",
            "watchthem.ct.ws",
            None
        ));
        assert!(!should_allow_navigation(
            "https://ads.example/script-jump",
            "watchthem.ct.ws",
            None
        ));
    }

    #[test]
    fn allows_a_approved_external_click_url() {
        assert!(should_allow_navigation(
            "https://example.org/",
            "watchthem.ct.ws",
            Some("https://example.org/")
        ));
    }

    #[test]
    fn rejects_deceptive_hosts_and_non_web_schemes() {
        assert!(!should_allow_navigation(
            "https://watchthem.ct.ws.attacker.test/",
            "watchthem.ct.ws",
            None
        ));
        assert!(!should_allow_navigation(
            "javascript:alert(1)",
            "watchthem.ct.ws",
            Some("javascript:alert(1)")
        ));
        assert!(!should_allow_navigation(
            "not a url",
            "watchthem.ct.ws",
            Some("not a url")
        ));
    }

    #[test]
    fn embedded_fallback_icon_is_valid() {
        assert!(icon_from_bytes(FALLBACK_ICON).is_some());
    }

    #[test]
    fn finds_icon_links_in_page_head() {
        let base = Url::parse("https://watchthem.ct.ws/").unwrap();
        let html = r#"
            <head>
                <link rel="stylesheet" href="/style.css">
                <link rel="shortcut icon" href="/assets/favicon.ico">
                <link rel="apple-touch-icon" href="https://cdn.example/icon.png">
            </head>
        "#;

        let urls = icon_urls_from_html(html, &base);

        assert_eq!(
            urls.iter().map(Url::as_str).collect::<Vec<_>>(),
            vec![
                "https://watchthem.ct.ws/assets/favicon.ico",
                "https://cdn.example/icon.png"
            ]
        );
    }
}
