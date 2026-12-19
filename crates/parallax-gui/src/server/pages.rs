//! SSR HTML entrypoints, embedded static assets, anti-FOWT theme boot script,
//! health check, and PWA manifest/favicon hooks.

use axum::extract::{Path as AxumPath, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use dioxus::prelude::*;

use crate::ui::{NavView, SsrApp};

use super::auth::resolve_auth;
use super::security::{json_error, security_headers, with_security};
use super::snapshot::build_snapshot;
use super::{GuiState, EMBEDDED_ASSETS, HAS_BUNDLED_ASSETS};

const ASSET_BOOT_JS: &str =
    "import init from '/assets/parallax_gui_web.js';\ninit({ module_or_path: '/assets/parallax_gui_web_bg.wasm' });\n";

/// Tiny synchronous `<head>` script (same-origin `'self'`, no inline CSP
/// exception needed) that restores the persisted theme class and
/// `<meta name="theme-color">` before first paint to prevent a flash of the
/// wrong theme. With no saved choice (or `"system"`), it follows the OS
/// preference and stays in sync while the page is open.
const ASSET_THEME_JS: &str = "try{var q=matchMedia('(prefers-color-scheme: light)'),\
s=function(l){document.documentElement.classList.toggle('light',l);\
var t=document.querySelector('meta[name=\"theme-color\"]');if(t)t.setAttribute('content',l?'#f4f5f7':'#0b0c0e');},\
f=function(){var m=localStorage.getItem('parallax-theme');\
if(m==='light'||m==='dark')return;s(q.matches);};\
var m0=localStorage.getItem('parallax-theme');\
s(m0==='light'||(m0!=='dark'&&q.matches));\
q.addEventListener('change',f);}catch(_){}\n";

/// Bead, Parallax's mascot, drawn live with WebGL (the brand kit's renderer).
const ASSET_BEAD_JS: &str = include_str!("../../../../assets/source/bead.js");

/// WebGL stage driver for the sign-in Bead porthole, Overview chrome Bead
/// snapshots, and sidebar Bead eye blink. Kept strictly to WebGL/canvas work.
const ASSET_BEAD_STAGE_JS: &str = include_str!("../../assets/js/bead-stage.js");

/// Allo (SIL OFL 1.1, full text in `assets/fonts/OFL.txt`), subset to Latin.
const ASSET_ALLO_WOFF2: &[u8] = include_bytes!("../../../../assets/fonts/Allo-latin.woff2");

const MANIFEST_JSON: &str = r##"{"name":"Parallax","short_name":"Parallax","start_url":"/","display":"standalone","background_color":"#0b0c0e","theme_color":"#0b0c0e","icons":[{"src":"/icon-192.png","sizes":"192x192","type":"image/png","purpose":"any"},{"src":"/icon-512.png","sizes":"512x512","type":"image/png","purpose":"any"},{"src":"/icon-maskable-512.png","sizes":"512x512","type":"image/png","purpose":"maskable"}]}"##;

/// Official gateway favicons and PWA icons embedded from `assets/gateway/`.
const GATEWAY_ICONS: &[(&str, &str, &[u8])] = &[
    (
        "favicon.ico",
        "image/x-icon",
        include_bytes!("../../../../assets/gateway/favicon.ico"),
    ),
    (
        "favicon-32.png",
        "image/png",
        include_bytes!("../../../../assets/gateway/favicon-32.png"),
    ),
    (
        "favicon-180.png",
        "image/png",
        include_bytes!("../../../../assets/gateway/favicon-180.png"),
    ),
    (
        "favicon.svg",
        "image/svg+xml; charset=utf-8",
        include_bytes!("../../../../assets/gateway/favicon.svg"),
    ),
    (
        "apple-touch-icon.png",
        "image/png",
        include_bytes!("../../../../assets/gateway/apple-touch-icon.png"),
    ),
    (
        "icon-192.png",
        "image/png",
        include_bytes!("../../../../assets/gateway/icon-192.png"),
    ),
    (
        "icon-512.png",
        "image/png",
        include_bytes!("../../../../assets/gateway/icon-512.png"),
    ),
    (
        "icon-maskable-512.png",
        "image/png",
        include_bytes!("../../../../assets/gateway/icon-maskable-512.png"),
    ),
    (
        "favicon-connected.svg",
        "image/svg+xml; charset=utf-8",
        include_bytes!("../../../../assets/gateway/favicon-connected.svg"),
    ),
    (
        "favicon-connected-32.png",
        "image/png",
        include_bytes!("../../../../assets/gateway/favicon-connected-32.png"),
    ),
    (
        "favicon-connecting.svg",
        "image/svg+xml; charset=utf-8",
        include_bytes!("../../../../assets/gateway/favicon-connecting.svg"),
    ),
    (
        "favicon-connecting-32.png",
        "image/png",
        include_bytes!("../../../../assets/gateway/favicon-connecting-32.png"),
    ),
    (
        "favicon-disconnected.svg",
        "image/svg+xml; charset=utf-8",
        include_bytes!("../../../../assets/gateway/favicon-disconnected.svg"),
    ),
    (
        "favicon-disconnected-32.png",
        "image/png",
        include_bytes!("../../../../assets/gateway/favicon-disconnected-32.png"),
    ),
    (
        "favicon-attention.svg",
        "image/svg+xml; charset=utf-8",
        include_bytes!("../../../../assets/gateway/favicon-attention.svg"),
    ),
    (
        "favicon-attention-32.png",
        "image/png",
        include_bytes!("../../../../assets/gateway/favicon-attention-32.png"),
    ),
];

/// Official Parallax brand marks, wordmarks, and lockups embedded from `assets/`.
const BRAND_ASSETS: &[(&str, &str, &[u8])] = &[
    (
        "mark.svg",
        "image/svg+xml; charset=utf-8",
        include_bytes!("../../../../assets/brand/mark.svg"),
    ),
    (
        "mark-color.svg",
        "image/svg+xml; charset=utf-8",
        include_bytes!("../../../../assets/client/app.svg"),
    ),
    (
        "mark-color-32.png",
        "image/png",
        include_bytes!("../../../../assets/client/app-linux-32.png"),
    ),
    (
        "wordmark-dark.svg",
        "image/svg+xml; charset=utf-8",
        include_bytes!("../../../../assets/brand/wordmark-dark.svg"),
    ),
    (
        "wordmark-light.svg",
        "image/svg+xml; charset=utf-8",
        include_bytes!("../../../../assets/brand/wordmark-light.svg"),
    ),
    (
        "lockup-dark.svg",
        "image/svg+xml; charset=utf-8",
        include_bytes!("../../../../assets/brand/lockup-dark.svg"),
    ),
    (
        "lockup-light.svg",
        "image/svg+xml; charset=utf-8",
        include_bytes!("../../../../assets/brand/lockup-light.svg"),
    ),
    (
        "lockup-stacked-dark.svg",
        "image/svg+xml; charset=utf-8",
        include_bytes!("../../../../assets/brand/lockup-stacked-dark.svg"),
    ),
    (
        "lockup-stacked-light.svg",
        "image/svg+xml; charset=utf-8",
        include_bytes!("../../../../assets/brand/lockup-stacked-light.svg"),
    ),
];

pub(crate) async fn healthz() -> Response {
    with_security((StatusCode::OK, "ok").into_response(), "no-store")
}

pub(crate) async fn gateway_icon(uri: Uri) -> Response {
    let name = uri.path().trim_start_matches('/');
    if let Some(&(_, mime, bytes)) = GATEWAY_ICONS.iter().find(|&&(p, _, _)| p == name) {
        let mut resp = (StatusCode::OK, [(CONTENT_TYPE, mime)], bytes).into_response();
        security_headers(resp.headers_mut(), "no-cache");
        return resp;
    }
    with_security(
        (StatusCode::NOT_FOUND, "not found").into_response(),
        "no-store",
    )
}

pub(crate) async fn brand_asset(AxumPath(name): AxumPath<String>) -> Response {
    let clean = name.trim_start_matches('/');
    if let Some(&(_, mime, bytes)) = BRAND_ASSETS.iter().find(|&&(p, _, _)| p == clean) {
        let mut resp = (StatusCode::OK, [(CONTENT_TYPE, mime)], bytes).into_response();
        security_headers(resp.headers_mut(), "no-cache");
        return resp;
    }
    with_security(
        (StatusCode::NOT_FOUND, "not found").into_response(),
        "no-store",
    )
}

pub(crate) async fn manifest_webmanifest() -> Response {
    let mut resp = (
        StatusCode::OK,
        [(CONTENT_TYPE, "application/manifest+json; charset=utf-8")],
        MANIFEST_JSON,
    )
        .into_response();
    security_headers(resp.headers_mut(), "no-cache");
    resp
}

pub(crate) async fn asset_boot_js() -> Response {
    let mut resp = (
        StatusCode::OK,
        [(CONTENT_TYPE, "text/javascript; charset=utf-8")],
        ASSET_BOOT_JS,
    )
        .into_response();
    security_headers(resp.headers_mut(), "no-cache");
    resp
}

pub(crate) async fn asset_bead_js() -> Response {
    let mut resp = (
        StatusCode::OK,
        [(CONTENT_TYPE, "text/javascript; charset=utf-8")],
        ASSET_BEAD_JS,
    )
        .into_response();
    security_headers(resp.headers_mut(), "no-cache");
    resp
}

pub(crate) async fn asset_bead_stage_js() -> Response {
    let mut resp = (
        StatusCode::OK,
        [(CONTENT_TYPE, "text/javascript; charset=utf-8")],
        ASSET_BEAD_STAGE_JS,
    )
        .into_response();
    security_headers(resp.headers_mut(), "no-cache");
    resp
}

pub(crate) async fn asset_allo_woff2() -> Response {
    let mut resp = (
        StatusCode::OK,
        [(CONTENT_TYPE, "font/woff2")],
        ASSET_ALLO_WOFF2,
    )
        .into_response();
    security_headers(resp.headers_mut(), "public, max-age=86400");
    resp
}

pub(crate) async fn asset_theme_js() -> Response {
    let mut resp = (
        StatusCode::OK,
        [(CONTENT_TYPE, "text/javascript; charset=utf-8")],
        ASSET_THEME_JS,
    )
        .into_response();
    security_headers(resp.headers_mut(), "no-cache");
    resp
}

pub(crate) async fn asset_embedded(AxumPath(path): AxumPath<String>) -> Response {
    let clean = path.trim_start_matches('/');
    if let Ok(idx) = EMBEDDED_ASSETS.binary_search_by_key(&clean, |&(p, _, _)| p) {
        let (_, mime, bytes) = EMBEDDED_ASSETS[idx];
        let mut resp = (StatusCode::OK, [(CONTENT_TYPE, mime)], bytes).into_response();
        security_headers(resp.headers_mut(), "no-cache");
        return resp;
    }
    with_security(
        (StatusCode::NOT_FOUND, "not found").into_response(),
        "no-store",
    )
}

pub(crate) async fn index_page(
    State(state): State<GuiState>,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let auth = match resolve_auth(&state, &headers).await {
        Ok(st) => st,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let snapshot = if auth.authenticated {
        state
            .backend
            .snapshot()
            .and_then(|v| build_snapshot(&v).ok())
    } else {
        None
    };
    let initial_view = NavView::from_path(uri.path());
    let title = format!("{} · Parallax", initial_view.title());
    let rendered = dioxus_ssr::render_element(rsx! {
        SsrApp { auth, snapshot, initial_view }
    });
    let boot_tag = if HAS_BUNDLED_ASSETS {
        r#"<script type="module" src="/assets/boot.js"></script>"#
    } else {
        ""
    };
    let html = format!(
        "<!DOCTYPE html>\
         <html lang=\"en\">\
         <head>\
           <meta charset=\"utf-8\">\
           <meta name=\"viewport\" content=\"width=device-width, initial-scale=1, viewport-fit=cover\">\
           <meta name=\"theme-color\" content=\"#0b0c0e\">\
           <meta name=\"mobile-web-app-capable\" content=\"yes\">\
           <meta name=\"apple-mobile-web-app-capable\" content=\"yes\">\
           <meta name=\"apple-mobile-web-app-status-bar-style\" content=\"black-translucent\">\
           <meta name=\"apple-mobile-web-app-title\" content=\"Parallax\">\
           <title>{title}</title>\
           <link id=\"px-fav-32\" rel=\"icon\" type=\"image/png\" sizes=\"32x32\" href=\"/brand/mark-color-32.png\">\
           <link id=\"px-fav-svg\" rel=\"icon\" type=\"image/svg+xml\" href=\"/brand/mark-color.svg\">\
           <link rel=\"apple-touch-icon\" sizes=\"180x180\" href=\"/apple-touch-icon.png\">\
           <link rel=\"manifest\" href=\"/manifest.webmanifest\">\
           <script src=\"/assets/theme.js\"></script>\
           <script src=\"/assets/bead.js\" defer></script>\
           <script src=\"/assets/bead-stage.js\" defer></script>\
           <link rel=\"stylesheet\" href=\"/assets/app.css\">\
         </head>\
         <body>\
           <div id=\"main\">{rendered}</div>\
           {boot_tag}\
         </body>\
         </html>"
    );
    with_security(Html(html).into_response(), "no-store")
}
