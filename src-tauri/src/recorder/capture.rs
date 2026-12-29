//! Snapshots of the app's own web view. WebKit draws these itself, so macOS never asks for
//! the Screen Recording permission. Only page content is captured: no title bar, no dialogs.

use super::clip::Frame;
use block2::RcBlock;
use objc2::MainThreadOnly;
use objc2_app_kit::NSImage;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    kCGColorSpaceSRGB, CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
    CGInterpolationQuality,
};
use objc2_foundation::NSError;
use objc2_web_kit::{WKSnapshotConfiguration, WKWebView};
use std::{cell::Cell, time::Duration};
use tokio::sync::oneshot;

const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy)]
pub enum Size {
    /// This wide, and as high as the window's shape needs.
    Width(u32),
    /// Exactly this size, letterboxed. Keeps an animation whole when the window is resized.
    Exact(u32, u32),
}

/// Snapshot the window.
pub async fn snapshot(
    window: &tauri::WebviewWindow,
    size: Size,
) -> Result<Frame, String> {
    let (tx, rx) = oneshot::channel();
    window
        .with_webview(move |webview| {
            // SAFETY: on macOS `inner()` is the live WKWebView, and this closure runs on the
            // main thread, where WebKit must be called.
            let Some(view) = (unsafe { webview.inner().cast::<WKWebView>().as_ref() }) else {
                let _ = tx.send(Err("The app window has no web view".to_string()));
                return;
            };
            let mtm = view.mtm();
            let tx = Cell::new(Some(tx));
            let done = RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
                // SAFETY: WebKit passes either a valid image or a valid error, or null.
                let result = match (unsafe { image.as_ref() }, unsafe { error.as_ref() }) {
                    (Some(image), _) => to_frame(image, size),
                    (None, Some(e)) => Err(e.localizedDescription().to_string()),
                    (None, None) => Err("WebKit returned no image".to_string()),
                };
                if let Some(tx) = tx.take() {
                    let _ = tx.send(result);
                }
            });
            // The view also spans the title bar, which shows up as a blank strip below the
            // page. Leave that height out.
            let mut rect = view.bounds();
            rect.size.height -= view.safeAreaInsets().top;
            // SAFETY: main thread, as above. `done` matches the completion handler's
            // signature; WebKit copies it.
            unsafe {
                let config = WKSnapshotConfiguration::new(mtm);
                config.setRect(rect);
                view.takeSnapshotWithConfiguration_completionHandler(Some(&config), &done);
            }
        })
        .map_err(|e| e.to_string())?;
    tokio::time::timeout(SNAPSHOT_TIMEOUT, rx)
        .await
        .map_err(|_| "Timed out capturing the window".to_string())?
        .map_err(|_| "Capturing the window was cancelled".to_string())?
}

/// Scale an image to the output size as opaque sRGB RGBA.
fn to_frame(image: &NSImage, size: Size) -> Result<Frame, String> {
    // SAFETY: null rect, no context and no hints are all documented as valid.
    let source =
        unsafe { image.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None) }
            .ok_or("The window snapshot has no pixels")?;
    let (src_w, src_h) = (
        CGImage::width(Some(&source)) as f64,
        CGImage::height(Some(&source)) as f64,
    );
    if src_w < 1.0 || src_h < 1.0 {
        return Err("The app window is empty".into());
    }
    let (width, height) = match size {
        Size::Width(w) => (w, (f64::from(w) * src_h / src_w).round().max(1.0) as u32),
        Size::Exact(w, h) => (w, h),
    };
    let (out_w, out_h) = (f64::from(width), f64::from(height));
    let scale = (out_w / src_w).min(out_h / src_h);
    let fitted = CGSize { width: src_w * scale, height: src_h * scale };
    let origin = CGPoint { x: (out_w - fitted.width) / 2.0, y: (out_h - fitted.height) / 2.0 };

    // SAFETY: a constant exported by CoreGraphics.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))
        .ok_or("The sRGB color space is unavailable")?;
    let row = width as usize * 4;
    let mut rgba = vec![0u8; row * height as usize];
    {
        // SAFETY: `rgba` holds height * row bytes and outlives the context, which is dropped
        // at the end of this block.
        let context = unsafe {
            CGBitmapContextCreate(
                rgba.as_mut_ptr().cast(),
                width as usize,
                height as usize,
                8,
                row,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .ok_or("Could not create the frame buffer")?;
        let context = Some(&*context);
        let full = CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize { width: out_w, height: out_h },
        };
        CGContext::set_rgb_fill_color(context, 0.0, 0.0, 0.0, 1.0);
        CGContext::fill_rect(context, full);
        CGContext::set_interpolation_quality(context, CGInterpolationQuality::High);
        CGContext::draw_image(context, CGRect { origin, size: fitted }, Some(&source));
    }
    Ok(Frame { width, height, rgba })
}
