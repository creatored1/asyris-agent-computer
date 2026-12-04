//! Native screenshots straight from the X server (no external tools):
//! GetImage on the root window + XFIXES cursor overlay, then PNG/JPEG.

use image::{imageops::FilterType, ImageBuffer, Rgba, RgbaImage};
use std::os::unix::net::UnixStream;
use x11rb::{
    connection::Connection,
    protocol::{xfixes::ConnectionExt as _, xproto::{ConnectionExt as _, ImageFormat}},
    rust_connection::{DefaultStream, RustConnection},
};

pub struct Shot {
    pub png_or_jpeg: Vec<u8>,
    pub mime: &'static str,
    pub screen_w: u32,
    pub screen_h: u32,
    pub out_w: u32,
    pub out_h: u32,
}

pub fn capture(display: u32, cookie: &[u8], max_w: Option<u32>, scale: Option<f32>, jpeg: bool, cursor: bool) -> anyhow::Result<Shot> {
    let sock = UnixStream::connect(format!("/tmp/.X11-unix/X{display}"))?;
    let (stream, _) = DefaultStream::from_unix_stream(sock)?;
    let conn = RustConnection::connect_to_stream_with_auth_info(
        stream,
        0,
        b"MIT-MAGIC-COOKIE-1".to_vec(),
        cookie.to_vec(),
    )?;
    let screen = &conn.setup().roots[0];
    let (w, h, root) = (screen.width_in_pixels as u32, screen.height_in_pixels as u32, screen.root);
    let reply = conn.get_image(ImageFormat::Z_PIXMAP, root, 0, 0, w as u16, h as u16, !0)?.reply()?;
    // 24/32-bit TrueColor ZPixmap on little-endian = B,G,R,X per pixel.
    let data = reply.data;
    anyhow::ensure!(data.len() >= (w * h * 4) as usize, "unexpected image depth {}", reply.depth);
    let mut img: RgbaImage = ImageBuffer::from_fn(w, h, |x, y| {
        let i = ((y * w + x) * 4) as usize;
        Rgba([data[i + 2], data[i + 1], data[i], 255])
    });

    if cursor {
        if conn.xfixes_query_version(5, 0).ok().and_then(|c| c.reply().ok()).is_some() {
            if let Ok(Ok(c)) = conn.xfixes_get_cursor_image().map(|c| c.reply()) {
                let (cw, ch) = (c.width as i32, c.height as i32);
                let ox = c.x as i32 - c.xhot as i32;
                let oy = c.y as i32 - c.yhot as i32;
                for cy in 0..ch {
                    for cx in 0..cw {
                        let p = c.cursor_image[(cy * cw + cx) as usize];
                        let a = (p >> 24) & 0xff;
                        if a == 0 { continue; }
                        let (px, py) = (ox + cx, oy + cy);
                        if px < 0 || py < 0 || px >= w as i32 || py >= h as i32 { continue; }
                        // premultiplied ARGB
                        let dst = img.get_pixel_mut(px as u32, py as u32);
                        let inv = 255 - a;
                        let blend = |s: u32, d: u8| ((s + (d as u32 * inv) / 255).min(255)) as u8;
                        *dst = Rgba([
                            blend((p >> 16) & 0xff, dst[0]),
                            blend((p >> 8) & 0xff, dst[1]),
                            blend(p & 0xff, dst[2]),
                            255,
                        ]);
                    }
                }
            }
        }
    }

    let mut target_w = w;
    if let Some(s) = scale { target_w = ((w as f32) * s.clamp(0.05, 1.0)).round() as u32; }
    if let Some(m) = max_w { target_w = target_w.min(m.max(16)); }
    if target_w < w {
        let target_h = ((h as u64 * target_w as u64) / w as u64) as u32;
        img = image::imageops::resize(&img, target_w, target_h.max(1), FilterType::Triangle);
    }
    let (out_w, out_h) = img.dimensions();
    let mut buf = std::io::Cursor::new(Vec::new());
    if jpeg {
        let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 80).encode_image(&rgb)?;
    } else {
        img.write_to(&mut buf, image::ImageFormat::Png)?;
    }
    Ok(Shot { png_or_jpeg: buf.into_inner(), mime: if jpeg { "image/jpeg" } else { "image/png" }, screen_w: w, screen_h: h, out_w, out_h })
}
