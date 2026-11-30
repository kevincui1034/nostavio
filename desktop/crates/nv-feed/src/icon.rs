//! Company icons from the employer's own site (round 3, §5.5). Started by the host on its own
//! schedule, never because of a request.
//!
//! The pipeline, in order, each step a refusal when it fails:
//!
//! 1. The domain must be a public DNS name (letters, digits, `-`, dots; a letter TLD; no IP
//!    literal, no `localhost`, `.local`, `.internal`...).
//! 2. Resolve it first. Every address must be public: loopback, private, link-local, CGNAT,
//!    multicast, unspecified, documentation, benchmarking and reserved ranges are refused, for
//!    IPv4 and IPv6, IPv4-mapped and NAT64 forms included. One refused address refuses the
//!    name. The request then connects to that pinned address only (the HTTP client's resolver
//!    answers for that one name and refuses every other).
//! 3. HTTPS on port 443 only. `GET /` reads at most 256 KB (the rest is never downloaded), 8 s,
//!    no cookies, no referrer, at most two redirects, each HTTPS and on the same registrable
//!    domain (the configured domain or a subdomain of it; no public-suffix list, so a sibling
//!    like `www.x` -> `x` is refused when `www.x` was configured).
//! 4. Candidates from the page's `<head>`, read as text (nothing runs; comments, scripts,
//!    styles and templates are skipped): `apple-touch-icon`, the largest PNG `rel=icon` at or
//!    under 512 px, then `/apple-touch-icon.png`, `/favicon.ico`. Each must be on the same
//!    registrable domain; an off-site candidate is skipped.
//! 5. The icon: at most 512 KB, content type and magic bytes must agree (PNG, ICO, JPEG); SVG
//!    is refused. Decoded under limits (at most 1024 x 1024, a bounded allocation; a PNG's
//!    declared size is checked before decoding), fitted into 96 x 96 on a transparent square
//!    and re-encoded as PNG. Only those bytes leave this module.
//!
//! The HTTP layer and the resolver are injectable ([`IconHttp`], [`IconResolver`]) so tests run
//! on a loopback server; plain HTTP to loopback exists only with the `icon-test-loopback`
//! feature, which only nv-feed's own tests enable.

use std::io::Cursor;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use tokio::sync::Mutex;
/// The URL type [`IconHttp`] takes (re-exported so an implementation needs no `url` import).
pub use url::Url;

use crate::{PER_HOST_INTERVAL, RateLimiter, USER_AGENT};

/// Largest page read (`GET /`): bytes past this are never downloaded.
pub const PAGE_MAX_BYTES: usize = 256 * 1024;
/// Largest icon accepted.
pub const ICON_MAX_BYTES: usize = 512 * 1024;
/// Whole-request timeout.
pub const ICON_TIMEOUT: Duration = Duration::from_secs(8);
/// Redirects followed per fetch (a third is refused).
pub const MAX_REDIRECTS: u8 = 2;
/// Largest declared icon size accepted for decoding.
pub const MAX_SOURCE_DIM: u32 = 1024;
/// Largest `sizes` a `<link>` candidate may declare.
pub const MAX_LINK_SIZE: u32 = 512;
/// Side of the icon this module returns.
pub const ICON_SIZE: u32 = 96;
/// Decoder allocation cap (a 1024 x 1024 RGBA16 image is 8 MiB).
const MAX_DECODE_ALLOC: u64 = 16 * 1024 * 1024;
/// Candidates tried per fetch.
const MAX_CANDIDATES: usize = 6;
/// `<link>` tags read per page.
const MAX_LINKS: usize = 64;
/// A tag longer than this is skipped.
const MAX_TAG: usize = 8 * 1024;

/// Limits and the test switch. `Default` is production.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconConfig {
    pub page_max_bytes: usize,
    pub icon_max_bytes: usize,
    pub timeout: Duration,
    pub max_redirects: u8,
    pub max_source_dim: u32,
    /// Spacing between requests to one host.
    pub per_host_interval: Duration,
    /// Tests only: plain HTTP on this port, and loopback addresses allowed (every other
    /// refused range stays refused).
    #[cfg(feature = "icon-test-loopback")]
    pub loopback_http_port: Option<u16>,
}

impl Default for IconConfig {
    fn default() -> Self {
        IconConfig {
            page_max_bytes: PAGE_MAX_BYTES,
            icon_max_bytes: ICON_MAX_BYTES,
            timeout: ICON_TIMEOUT,
            max_redirects: MAX_REDIRECTS,
            max_source_dim: MAX_SOURCE_DIM,
            per_host_interval: PER_HOST_INTERVAL,
            #[cfg(feature = "icon-test-loopback")]
            loopback_http_port: None,
        }
    }
}

impl IconConfig {
    /// The test switch: plain HTTP to loopback on `port`.
    fn plain_port(&self) -> Option<u16> {
        #[cfg(feature = "icon-test-loopback")]
        {
            self.loopback_http_port
        }
        #[cfg(not(feature = "icon-test-loopback"))]
        {
            None
        }
    }
}

/// Why an icon could not be had. Messages carry hosts and limits, never page contents.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IconError {
    #[error("not a public domain name")]
    BadDomain,
    #[error("{host} did not resolve")]
    Resolve { host: String },
    #[error("{host} resolves to an address that is not public")]
    Forbidden { host: String },
    #[error("{host} is not on the company's domain")]
    OffSite { host: String },
    #[error("only HTTPS on port 443")]
    Scheme,
    #[error("more than {0} redirects")]
    TooManyRedirects(u8),
    #[error("answered {0}")]
    Status(u16),
    #[error("request failed: {0}")]
    Http(String),
    #[error("timed out")]
    Timeout,
    #[error("larger than {0} bytes")]
    TooLarge(usize),
    #[error("SVG icons are not used")]
    Svg,
    #[error("the content type and the bytes do not agree")]
    Mismatch,
    #[error("not a PNG, ICO or JPEG")]
    NotAnImage,
    #[error("declared {w}x{h}, more than allowed")]
    Dimensions { w: u32, h: u32 },
    #[error("cannot decode: {0}")]
    Decode(String),
    #[error("no usable icon ({0})")]
    NoIcon(String),
}

impl IconError {
    /// The domain itself is refused (not a public name, a non-public address, or its page
    /// sends us off the domain): never fetched again until the domain is set again.
    pub fn is_refusal(&self) -> bool {
        matches!(
            self,
            IconError::BadDomain | IconError::Forbidden { .. } | IconError::OffSite { .. }
        )
    }
}

pub type IconResult<T> = std::result::Result<T, IconError>;

/// A decoded, re-encoded icon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedIcon {
    /// 96 x 96 PNG, made here.
    pub png: Vec<u8>,
    /// What it was made from.
    pub format: IconFormat,
    /// The source's size.
    pub source_width: u32,
    pub source_height: u32,
    /// Where it came from (a public URL on the company's domain).
    pub url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconFormat {
    Png,
    Ico,
    Jpeg,
}

// ---------------------------------------------------------------------------------------------
// Names and addresses (pure)

/// A public DNS name: 2+ labels of `[a-z0-9-]` (1 to 63, no `-` at either end), at most 253
/// characters, a TLD of letters (or `xn--`), and not a local-only name.
pub fn is_public_domain(d: &str) -> bool {
    if d.is_empty() || d.len() > 253 || d != d.to_ascii_lowercase() || d.ends_with('.') {
        return false;
    }
    let labels: Vec<&str> = d.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let ok_label = |l: &&str| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    if !labels.iter().all(ok_label) {
        return false;
    }
    let tld = labels[labels.len() - 1];
    let tld_ok = tld.starts_with("xn--") || tld.bytes().all(|b| b.is_ascii_lowercase());
    const LOCAL: &[&str] = &[
        "localhost",
        "local",
        "internal",
        "intranet",
        "lan",
        "home",
        "corp",
        "private",
        "localdomain",
        "onion",
        "arpa",
        "invalid",
    ];
    tld_ok && tld.len() >= 2 && !LOCAL.contains(&tld) && !d.ends_with(".home.arpa")
}

/// `host` is `domain` or a subdomain of it (the conservative "same registrable domain").
pub fn on_domain(host: &str, domain: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == domain
        || (host.len() > domain.len()
            && host.ends_with(domain)
            && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
}

/// A public unicast address (see the module docs for what is refused).
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => is_public_v6(v6),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let refused = a == 0                                   // "this network", unspecified
        || a == 10                                         // private
        || a == 127                                        // loopback
        || (a == 100 && (64..=127).contains(&b))           // CGNAT
        || (a == 169 && b == 254)                          // link-local
        || (a == 172 && (16..=31).contains(&b))            // private
        || (a == 192 && b == 168)                          // private
        || (a == 192 && b == 0 && c == 0)                  // IETF protocol assignments
        || (a == 192 && b == 0 && c == 2)                  // documentation
        || (a == 198 && (b == 18 || b == 19))              // benchmarking
        || (a == 198 && b == 51 && c == 100)               // documentation
        || (a == 203 && b == 0 && c == 113)                // documentation
        || a >= 224; // multicast, reserved, broadcast
    !refused
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_v4(v4);
    }
    let s = ip.segments();
    // NAT64 (64:ff9b::/96): judge the embedded IPv4 address.
    if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
        let v4 = Ipv4Addr::new((s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8);
        return is_public_v4(v4);
    }
    // 6to4 (2002::/16): the embedded IPv4 address.
    if s[0] == 0x2002 {
        let v4 = Ipv4Addr::new((s[1] >> 8) as u8, s[1] as u8, (s[2] >> 8) as u8, s[2] as u8);
        return is_public_v4(v4);
    }
    let refused = ip.is_unspecified()
        || ip.is_loopback()
        || s[0..6] == [0, 0, 0, 0, 0, 0]          // IPv4-compatible (deprecated) and ::/96
        || (s[0] & 0xfe00) == 0xfc00              // unique local (private)
        || (s[0] & 0xffc0) == 0xfe80              // link-local
        || (s[0] & 0xffc0) == 0xfec0              // site-local (deprecated)
        || (s[0] & 0xff00) == 0xff00              // multicast
        || (s[0] == 0x2001 && s[1] == 0x0db8)     // documentation
        || (s[0] == 0x2001 && s[1] == 0)          // Teredo
        || (s[0] == 0x0100 && s[1..4] == [0, 0, 0]); // discard-only
    !refused
}

/// Loopback (allowed only under the test switch).
fn is_loopback(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v| v.is_loopback()),
    }
}

// ---------------------------------------------------------------------------------------------
// Bytes (pure)

/// The format the bytes say they are.
pub fn sniff(b: &[u8]) -> Option<IconFormat> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(IconFormat::Png)
    } else if b.starts_with(&[0, 0, 1, 0]) && b.len() >= 6 && (b[4] != 0 || b[5] != 0) {
        Some(IconFormat::Ico)
    } else if b.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(IconFormat::Jpeg)
    } else {
        None
    }
}

/// The format a `Content-Type` names. `Err(Svg)` for SVG; `Ok(None)` for anything else.
fn declared(content_type: Option<&str>) -> IconResult<Option<IconFormat>> {
    let Some(ct) = content_type else {
        return Ok(None);
    };
    let ct = ct
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    Ok(match ct.as_str() {
        "image/png" | "image/x-png" => Some(IconFormat::Png),
        "image/x-icon" | "image/vnd.microsoft.icon" | "image/ico" | "image/icon" => {
            Some(IconFormat::Ico)
        }
        "image/jpeg" | "image/jpg" | "image/pjpeg" => Some(IconFormat::Jpeg),
        "image/svg+xml" => return Err(IconError::Svg),
        _ => None,
    })
}

/// Looks like SVG or other markup (`<svg`, `<?xml`), after white space and a BOM.
fn looks_like_markup(b: &[u8]) -> bool {
    let b = b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(b);
    let start = b
        .iter()
        .position(|c| !c.is_ascii_whitespace())
        .unwrap_or(b.len());
    b[start..].first() == Some(&b'<')
}

/// The content type and the magic bytes must agree; SVG is refused.
pub fn check_type(content_type: Option<&str>, body: &[u8]) -> IconResult<IconFormat> {
    let said = declared(content_type)?;
    if looks_like_markup(body) {
        return Err(IconError::Svg);
    }
    let is = sniff(body).ok_or(IconError::NotAnImage)?;
    match said {
        Some(s) if s == is => Ok(is),
        _ => Err(IconError::Mismatch),
    }
}

/// A PNG's declared size (from `IHDR`), read before any decoding.
fn png_dimensions(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 24 || &b[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes([b[16], b[17], b[18], b[19]]);
    let h = u32::from_be_bytes([b[20], b[21], b[22], b[23]]);
    Some((w, h))
}

/// Decode under limits, fit into `ICON_SIZE` x `ICON_SIZE` (transparent padding), encode PNG.
/// Returns the PNG and the source's size.
pub fn normalize(body: &[u8], format: IconFormat, max_dim: u32) -> IconResult<(Vec<u8>, u32, u32)> {
    if format == IconFormat::Png
        && let Some((w, h)) = png_dimensions(body)
        && (w > max_dim || h > max_dim || w == 0 || h == 0)
    {
        return Err(IconError::Dimensions { w, h });
    }
    let fmt = match format {
        IconFormat::Png => image::ImageFormat::Png,
        IconFormat::Ico => image::ImageFormat::Ico,
        IconFormat::Jpeg => image::ImageFormat::Jpeg,
    };
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(max_dim);
    limits.max_image_height = Some(max_dim);
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    let mut reader = image::ImageReader::with_format(Cursor::new(body), fmt);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| match e {
        image::ImageError::Limits(_) => IconError::Dimensions { w: 0, h: 0 },
        other => IconError::Decode(other.to_string().chars().take(120).collect()),
    })?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return Err(IconError::Decode("empty image".into()));
    }
    let rgba = img.to_rgba8();
    let scale = f64::from(ICON_SIZE) / f64::from(w.max(h));
    let nw = ((f64::from(w) * scale).round() as u32).clamp(1, ICON_SIZE);
    let nh = ((f64::from(h) * scale).round() as u32).clamp(1, ICON_SIZE);
    let fitted = image::imageops::resize(&rgba, nw, nh, image::imageops::FilterType::Lanczos3);
    let mut canvas = image::RgbaImage::new(ICON_SIZE, ICON_SIZE);
    image::imageops::overlay(
        &mut canvas,
        &fitted,
        i64::from((ICON_SIZE - nw) / 2),
        i64::from((ICON_SIZE - nh) / 2),
    );
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(canvas)
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| IconError::Decode(e.to_string().chars().take(120).collect()))?;
    Ok((out.into_inner(), w, h))
}

// ---------------------------------------------------------------------------------------------
// The page (pure)

#[derive(Debug, Clone, Default)]
struct LinkTag {
    rel: String,
    href: String,
    kind: String,
    sizes: String,
}

/// `<link>` tags in the document head, read as text. Comments, `<script>`, `<style>`,
/// `<template>`, `<textarea>`, `<title>` and `<xmp>` contents are skipped; reading stops at
/// `</head>` or `<body`.
fn head_links(html: &str) -> Vec<LinkTag> {
    let lower = html.to_ascii_lowercase();
    let b = lower.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = lower[i..].find('<') {
        i += off;
        let rest = &lower[i..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            i = match comment.find("-->") {
                Some(e) => i + 4 + e + 3,
                None => return out,
            };
            continue;
        }
        if rest.starts_with("</head") || tag_named(rest, "body") {
            return out;
        }
        let mut skipped = false;
        for raw in [
            "script", "style", "template", "textarea", "title", "xmp", "noembed",
        ] {
            if tag_named(rest, raw) {
                let close = format!("</{raw}");
                i = match rest.find(&close) {
                    Some(e) => i + e + close.len(),
                    None => return out,
                };
                skipped = true;
                break;
            }
        }
        if skipped {
            continue;
        }
        if tag_named(rest, "link") {
            let (tag, end) = read_tag(&html[i..], &lower[i..]);
            if let Some(t) = tag
                && out.len() < MAX_LINKS
            {
                out.push(t);
            }
            i += end.max(1);
            continue;
        }
        i += 1;
        if i >= b.len() {
            break;
        }
    }
    out
}

/// `rest` starts with `<name` followed by white space, `/` or `>`.
fn tag_named(rest: &str, name: &str) -> bool {
    let Some(after) = rest.strip_prefix('<').and_then(|r| r.strip_prefix(name)) else {
        return false;
    };
    matches!(
        after.as_bytes().first(),
        Some(b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' | b'/' | b'>')
    )
}

/// One `<link ...>` tag's attributes (from the original text, names lower-cased), and how many
/// bytes it spans. `None` for a tag longer than `MAX_TAG` or unterminated.
fn read_tag(orig: &str, lower: &str) -> (Option<LinkTag>, usize) {
    let ob = orig.as_bytes();
    let lb = lower.as_bytes();
    let mut i = "<link".len();
    let mut tag = LinkTag::default();
    loop {
        if i > MAX_TAG {
            // Skip to the next `>`, read nothing from it.
            let end = lower[i..].find('>').map_or(lower.len(), |e| i + e + 1);
            return (None, end);
        }
        while i < lb.len() && (lb[i].is_ascii_whitespace() || lb[i] == b'/') {
            i += 1;
        }
        if i >= lb.len() {
            return (None, lb.len());
        }
        if lb[i] == b'>' {
            return (Some(tag), i + 1);
        }
        let name_start = i;
        while i < lb.len() && !lb[i].is_ascii_whitespace() && !matches!(lb[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        let name = &lower[name_start..i];
        while i < lb.len() && lb[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < lb.len() && lb[i] == b'=' {
            i += 1;
            while i < lb.len() && lb[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < lb.len() && (lb[i] == b'"' || lb[i] == b'\'') {
                let q = lb[i];
                let start = i + 1;
                let Some(len) = ob[start..].iter().position(|&c| c == q) else {
                    return (None, lb.len());
                };
                value = orig[start..start + len].to_string();
                i = start + len + 1;
            } else {
                let start = i;
                while i < lb.len() && !lb[i].is_ascii_whitespace() && lb[i] != b'>' {
                    i += 1;
                }
                value = orig[start..i].to_string();
            }
        }
        // The first of a repeated attribute wins, as in a browser.
        let slot = match name {
            "rel" => Some(&mut tag.rel),
            "href" => Some(&mut tag.href),
            "type" => Some(&mut tag.kind),
            "sizes" => Some(&mut tag.sizes),
            _ => None,
        };
        if let Some(slot) = slot
            && slot.is_empty()
        {
            *slot = value;
        }
    }
}

/// The few entities an `href` carries.
fn decode_href(s: &str) -> String {
    s.trim()
        .replace("&amp;", "&")
        .replace("&#38;", "&")
        .replace("&#x26;", "&")
}

/// The largest `WxH` in a `sizes` attribute, `None` when none parses (`any`, empty).
fn largest_size(sizes: &str) -> Option<u32> {
    sizes
        .split_ascii_whitespace()
        .filter_map(|t| {
            let (w, h) = t
                .to_ascii_lowercase()
                .split_once('x')
                .map(|(a, b)| (a.parse::<u32>().ok(), b.parse::<u32>().ok()))?;
            Some(w?.max(h?))
        })
        .max()
}

/// The icon candidates for a page, best first, each an allowed URL on the company's domain:
/// `apple-touch-icon` links, PNG `rel=icon` links (largest at or under 512 px first, then
/// those of unknown size), then `/apple-touch-icon.png` and `/favicon.ico` on the page's own
/// origin. Off-site, non-HTTPS, SVG and oversized candidates are dropped.
pub fn icon_candidates(html: &str, page: &Url, domain: &str) -> Vec<Url> {
    icon_candidates_with(html, page, domain, None)
}

fn icon_candidates_with(html: &str, page: &Url, domain: &str, plain: Option<u16>) -> Vec<Url> {
    let mut touch: Vec<(Option<u32>, usize, Url)> = Vec::new();
    let mut pngs: Vec<(Option<u32>, usize, Url)> = Vec::new();
    for (n, l) in head_links(html).into_iter().enumerate() {
        let rels: Vec<String> = l
            .rel
            .split_ascii_whitespace()
            .map(str::to_ascii_lowercase)
            .collect();
        let is_touch = rels
            .iter()
            .any(|r| r == "apple-touch-icon" || r == "apple-touch-icon-precomposed");
        let is_icon = rels.iter().any(|r| r == "icon");
        if !is_touch && !is_icon {
            continue;
        }
        let href = decode_href(&l.href);
        if href.is_empty() || href.len() > 2048 {
            continue;
        }
        let Ok(url) = page.join(&href) else { continue };
        if allowed_url(&url, domain, plain).is_err() {
            continue;
        }
        let kind = l.kind.trim().to_ascii_lowercase();
        let path = url.path().to_ascii_lowercase();
        if kind.contains("svg") || path.ends_with(".svg") || path.ends_with(".svgz") {
            continue;
        }
        let size = largest_size(&l.sizes);
        if size.is_some_and(|s| s > MAX_LINK_SIZE) {
            continue;
        }
        if is_touch {
            touch.push((size, n, url));
        } else if kind == "image/png" || (kind.is_empty() && path.ends_with(".png")) {
            pngs.push((size, n, url));
        }
    }
    // Largest first; unknown sizes after the known ones; page order breaks ties.
    let order = |v: &mut Vec<(Option<u32>, usize, Url)>| {
        v.sort_by(|a, b| {
            b.0.is_some()
                .cmp(&a.0.is_some())
                .then(b.0.cmp(&a.0))
                .then(a.1.cmp(&b.1))
        })
    };
    order(&mut touch);
    order(&mut pngs);
    let mut out: Vec<Url> = Vec::new();
    for (_, _, u) in touch.into_iter().chain(pngs) {
        if !out.contains(&u) {
            out.push(u);
        }
    }
    for fixed in ["/apple-touch-icon.png", "/favicon.ico"] {
        if let Ok(u) = page.join(fixed)
            && allowed_url(&u, domain, plain).is_ok()
            && !out.contains(&u)
        {
            out.push(u);
        }
    }
    out
}

/// HTTPS on 443 on the company's domain (or, under the test switch, plain HTTP on its port).
fn allowed_url(u: &Url, domain: &str, plain: Option<u16>) -> IconResult<()> {
    let scheme_ok = match plain {
        Some(port) => u.scheme() == "http" && u.port() == Some(port),
        None => u.scheme() == "https" && u.port_or_known_default() == Some(443),
    };
    if !scheme_ok || !u.username().is_empty() || u.password().is_some() {
        return Err(IconError::Scheme);
    }
    match u.host() {
        Some(url::Host::Domain(h)) if on_domain(h, domain) => Ok(()),
        Some(h) => Err(IconError::OffSite {
            host: h.to_string(),
        }),
        None => Err(IconError::Scheme),
    }
}

// ---------------------------------------------------------------------------------------------
// The injectable outside world

/// DNS. The default asks the system.
pub trait IconResolver: Send + Sync {
    fn lookup<'a>(&'a self, host: &'a str) -> BoxFuture<'a, std::io::Result<Vec<IpAddr>>>;
}

/// The system resolver (`tokio::net::lookup_host`).
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemResolver;

impl IconResolver for SystemResolver {
    fn lookup<'a>(&'a self, host: &'a str) -> BoxFuture<'a, std::io::Result<Vec<IpAddr>>> {
        Box::pin(async move {
            let addrs = tokio::net::lookup_host((host, 443)).await?;
            Ok(addrs.map(|a| a.ip()).collect())
        })
    }
}

/// One response: the status, the two headers this module reads, and the body as read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HttpReply {
    pub status: u16,
    pub location: Option<String>,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

/// One GET to `url`, connecting only to `pinned`. `max_body`: with `truncate`, read at most
/// that many bytes and stop; without, fail with `TooLarge`.
pub trait IconHttp: Send + Sync {
    fn get<'a>(
        &'a self,
        url: &'a Url,
        pinned: IpAddr,
        accept: &'static str,
        max_body: usize,
        truncate: bool,
    ) -> BoxFuture<'a, IconResult<HttpReply>>;
}

/// reqwest, a fresh client per request whose resolver knows only the pinned name.
#[derive(Debug, Clone)]
pub struct ReqwestIconHttp {
    timeout: Duration,
    allow_http: bool,
}

impl ReqwestIconHttp {
    pub fn new(config: &IconConfig) -> ReqwestIconHttp {
        ReqwestIconHttp {
            timeout: config.timeout,
            allow_http: config.plain_port().is_some(),
        }
    }
}

/// Answers for one name with one address; refuses every other name.
struct Pinned {
    host: String,
    ip: IpAddr,
}

impl reqwest::dns::Resolve for Pinned {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let ok = name.as_str().eq_ignore_ascii_case(&self.host);
        let addr = SocketAddr::new(self.ip, 0);
        Box::pin(async move {
            if ok {
                let addrs: reqwest::dns::Addrs = Box::new(std::iter::once(addr));
                Ok(addrs)
            } else {
                Err("only the pinned name resolves".into())
            }
        })
    }
}

impl IconHttp for ReqwestIconHttp {
    fn get<'a>(
        &'a self,
        url: &'a Url,
        pinned: IpAddr,
        accept: &'static str,
        max_body: usize,
        truncate: bool,
    ) -> BoxFuture<'a, IconResult<HttpReply>> {
        Box::pin(async move {
            let host = url.host_str().ok_or(IconError::Scheme)?.to_string();
            let client = reqwest::Client::builder()
                .user_agent(USER_AGENT)
                .timeout(self.timeout)
                .connect_timeout(self.timeout)
                .redirect(reqwest::redirect::Policy::none())
                .referer(false)
                .no_proxy()
                .https_only(!self.allow_http)
                .dns_resolver(Arc::new(Pinned { host, ip: pinned }))
                .build()
                .map_err(|e| IconError::Http(e.without_url().to_string()))?;
            let fail = |e: reqwest::Error| {
                if e.is_timeout() {
                    IconError::Timeout
                } else {
                    IconError::Http(e.without_url().to_string())
                }
            };
            let mut resp = client
                .get(url.clone())
                .header(reqwest::header::ACCEPT, accept)
                .send()
                .await
                .map_err(fail)?;
            let header = |name: reqwest::header::HeaderName| {
                resp.headers()
                    .get(name)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string)
            };
            let mut reply = HttpReply {
                status: resp.status().as_u16(),
                location: header(reqwest::header::LOCATION),
                content_type: header(reqwest::header::CONTENT_TYPE),
                body: Vec::new(),
            };
            if !resp.status().is_success() {
                return Ok(reply);
            }
            if !truncate && resp.content_length().is_some_and(|n| n > max_body as u64) {
                return Err(IconError::TooLarge(max_body));
            }
            while let Some(chunk) = resp.chunk().await.map_err(fail)? {
                let room = max_body - reply.body.len();
                if chunk.len() > room {
                    if truncate {
                        reply.body.extend_from_slice(&chunk[..room]);
                        // Dropping the response closes the connection: nothing more is read.
                        return Ok(reply);
                    }
                    return Err(IconError::TooLarge(max_body));
                }
                reply.body.extend_from_slice(&chunk);
            }
            Ok(reply)
        })
    }
}

// ---------------------------------------------------------------------------------------------
// The fetcher

/// Fetches one company's icon at a time (the host runs one at a time).
pub struct IconFetcher {
    config: IconConfig,
    resolver: Arc<dyn IconResolver>,
    http: Arc<dyn IconHttp>,
    limiter: Mutex<RateLimiter>,
}

impl IconFetcher {
    /// The system resolver and reqwest.
    pub fn new(config: IconConfig) -> IconFetcher {
        let http = Arc::new(ReqwestIconHttp::new(&config));
        IconFetcher::with_parts(config, Arc::new(SystemResolver), http)
    }

    pub fn with_parts(
        config: IconConfig,
        resolver: Arc<dyn IconResolver>,
        http: Arc<dyn IconHttp>,
    ) -> IconFetcher {
        IconFetcher {
            limiter: Mutex::new(RateLimiter::new(config.per_host_interval)),
            config,
            resolver,
            http,
        }
    }

    pub fn config(&self) -> &IconConfig {
        &self.config
    }

    /// Resolve `host` and pick an address, refusing the name if any address is not public.
    async fn pin(&self, host: &str) -> IconResult<IpAddr> {
        let addrs = self
            .resolver
            .lookup(host)
            .await
            .map_err(|_| IconError::Resolve {
                host: host.to_string(),
            })?;
        let loopback_ok = self.config.plain_port().is_some();
        let allowed = |ip: IpAddr| is_public_ip(ip) || (loopback_ok && is_loopback(ip));
        if addrs.is_empty() {
            return Err(IconError::Resolve {
                host: host.to_string(),
            });
        }
        if !addrs.iter().all(|&ip| allowed(ip)) {
            return Err(IconError::Forbidden {
                host: host.to_string(),
            });
        }
        Ok(addrs[0])
    }

    /// GET with manual redirects: each hop allowed, re-resolved and pinned.
    async fn get_following(
        &self,
        start: Url,
        domain: &str,
        accept: &'static str,
        max_body: usize,
        truncate: bool,
    ) -> IconResult<(Url, HttpReply)> {
        let plain = self.config.plain_port();
        let mut url = start;
        let mut hops = 0u8;
        loop {
            allowed_url(&url, domain, plain)?;
            let host = url.host_str().ok_or(IconError::Scheme)?.to_string();
            let ip = self.pin(&host).await?;
            let wait = self.limiter.lock().await.reserve(&host, Instant::now());
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
            let reply = self.http.get(&url, ip, accept, max_body, truncate).await?;
            if (300..400).contains(&reply.status) {
                let Some(loc) = reply.location.as_deref() else {
                    return Err(IconError::Status(reply.status));
                };
                if hops >= self.config.max_redirects {
                    return Err(IconError::TooManyRedirects(self.config.max_redirects));
                }
                hops += 1;
                url = url
                    .join(loc.trim())
                    .map_err(|_| IconError::Status(reply.status))?;
                continue;
            }
            if reply.status != 200 {
                return Err(IconError::Status(reply.status));
            }
            return Ok((url, reply));
        }
    }

    /// The whole pipeline for one domain (see the module docs).
    pub async fn fetch(&self, domain: &str) -> IconResult<FetchedIcon> {
        let domain = domain.trim().trim_end_matches('.').to_ascii_lowercase();
        if !is_public_domain(&domain) {
            return Err(IconError::BadDomain);
        }
        let plain = self.config.plain_port();
        let root = match plain {
            Some(port) => format!("http://{domain}:{port}/"),
            None => format!("https://{domain}/"),
        };
        let root = Url::parse(&root).map_err(|_| IconError::BadDomain)?;
        // The name itself must be public before anything else.
        self.pin(&domain).await?;

        let page = self
            .get_following(
                root.clone(),
                &domain,
                "text/html,application/xhtml+xml",
                self.config.page_max_bytes,
                true,
            )
            .await;
        let candidates = match &page {
            Ok((final_url, reply)) => {
                let html_ish = reply.content_type.as_deref().is_none_or(|ct| {
                    let ct = ct.to_ascii_lowercase();
                    ct.contains("html") || ct.contains("xml")
                });
                let text = if html_ish {
                    String::from_utf8_lossy(&reply.body).into_owned()
                } else {
                    String::new()
                };
                icon_candidates_with(&text, final_url, &domain, plain)
            }
            // The page itself sends us off the domain (or to a refused address): the domain is
            // refused; nothing else is tried.
            Err(e) if e.is_refusal() => return Err(e.clone()),
            Err(_) => icon_candidates_with("", &root, &domain, plain),
        };

        let mut last: Option<IconError> = page.err();
        for url in candidates.into_iter().take(MAX_CANDIDATES) {
            match self.one_icon(url, &domain).await {
                Ok(icon) => return Ok(icon),
                Err(e) => last = Some(e),
            }
        }
        Err(IconError::NoIcon(
            last.map(|e| e.to_string())
                .unwrap_or_else(|| "no candidates".into()),
        ))
    }

    async fn one_icon(&self, url: Url, domain: &str) -> IconResult<FetchedIcon> {
        let (final_url, reply) = self
            .get_following(
                url,
                domain,
                "image/png,image/x-icon,image/vnd.microsoft.icon,image/jpeg",
                self.config.icon_max_bytes,
                false,
            )
            .await?;
        let format = check_type(reply.content_type.as_deref(), &reply.body)?;
        let (png, w, h) = normalize(&reply.body, format, self.config.max_source_dim)?;
        Ok(FetchedIcon {
            png,
            format,
            source_width: w,
            source_height: h,
            url: final_url.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_matched_by_name_only() {
        assert!(tag_named("<link rel=icon>", "link"));
        assert!(tag_named("<link/>", "link"));
        assert!(!tag_named("<linkx rel=icon>", "link"));
        assert!(!tag_named("<lin", "link"));
    }

    #[test]
    fn sizes_parse() {
        assert_eq!(largest_size("16x16 32x32"), Some(32));
        assert_eq!(largest_size("180X180"), Some(180));
        assert_eq!(largest_size("any"), None);
        assert_eq!(largest_size(""), None);
        assert_eq!(largest_size("x32 99999999999x1"), None);
    }
}
