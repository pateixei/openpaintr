//! Windows printing through the Win32 print dialog and GDI.

use std::{mem::size_of, sync::mpsc, thread};

use eframe::egui;
use windows_sys::Win32::{
    Foundation::{GlobalFree, HGLOBAL},
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteDC, GetDeviceCaps, HALFTONE,
        HDC, HORZRES, LOGPIXELSX, LOGPIXELSY, PHYSICALHEIGHT, PHYSICALOFFSETX, PHYSICALOFFSETY,
        PHYSICALWIDTH, SRCCOPY, SetStretchBltMode, StretchDIBits, VERTRES,
    },
    Storage::Xps::{DOCINFOW, EndDoc, EndPage, StartDocW, StartPage},
    UI::Controls::Dialogs::{
        COMMON_DLG_ERRORS, CommDlgExtendedError, PD_NOPAGENUMS, PD_NOSELECTION, PD_RETURNDC,
        PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGW, PrintDlgW,
    },
};

use crate::{
    i18n,
    printing::{PageSpec, PrintResult, PrintSnapshot, layout_image},
};

struct RepaintOnDrop(egui::Context);

impl Drop for RepaintOnDrop {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}

/// Owns the handles returned by `PrintDlgW`, including when the dialog fails.
struct PrintResources {
    dev_mode: HGLOBAL,
    dev_names: HGLOBAL,
    hdc: HDC,
}

impl PrintResources {
    fn from_dialog(dialog: &PRINTDLGW) -> Self {
        Self {
            dev_mode: dialog.hDevMode,
            dev_names: dialog.hDevNames,
            hdc: dialog.hDC,
        }
    }
}

impl Drop for PrintResources {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        if !self.hdc.is_null() {
            // SAFETY: `hdc` is owned by this guard and is deleted once here.
            unsafe {
                DeleteDC(self.hdc);
            }
        }
        if !self.dev_mode.is_null() {
            // SAFETY: `dev_mode` is a handle returned by `PrintDlgW` and is freed once here.
            unsafe {
                GlobalFree(self.dev_mode);
            }
        }
        if !self.dev_names.is_null() {
            // SAFETY: `dev_names` is a handle returned by `PrintDlgW` and is freed once here.
            unsafe {
                GlobalFree(self.dev_names);
            }
        }
    }
}

fn error(message: impl std::fmt::Display) -> PrintResult {
    let message = message.to_string();
    PrintResult::Error(i18n::format("print-error", &[&message]))
}

#[allow(unsafe_code)]
fn open_dialog(dialog: &mut PRINTDLGW) -> i32 {
    // SAFETY: `dialog` is a valid, initialized `PRINTDLGW` for the duration of the call.
    unsafe { PrintDlgW(dialog) }
}

#[allow(unsafe_code)]
fn extended_error() -> COMMON_DLG_ERRORS {
    // SAFETY: `CommDlgExtendedError` takes no arguments and has no pointer requirements.
    unsafe { CommDlgExtendedError() }
}

#[allow(unsafe_code)]
fn device_caps(hdc: HDC, index: i32) -> i32 {
    // SAFETY: `hdc` remains alive in `PrintResources` while this query is made.
    unsafe { GetDeviceCaps(hdc, index) }
}

#[allow(unsafe_code)]
fn start_doc(hdc: HDC, info: &DOCINFOW) -> i32 {
    // SAFETY: `info` and its UTF-16 strings remain alive for the duration of the call.
    unsafe { StartDocW(hdc, info) }
}

#[allow(unsafe_code)]
fn start_page(hdc: HDC) -> i32 {
    // SAFETY: `hdc` is a valid printer device context owned by `PrintResources`.
    unsafe { StartPage(hdc) }
}

#[allow(unsafe_code)]
fn set_stretch_mode(hdc: HDC) -> i32 {
    // SAFETY: `hdc` is a valid device context owned by `PrintResources`.
    unsafe { SetStretchBltMode(hdc, HALFTONE) }
}

#[allow(unsafe_code)]
fn stretch_dib(
    hdc: HDC,
    destination: [i32; 4],
    width: i32,
    height: i32,
    info: &BITMAPINFO,
    pixels: &[u8],
) -> i32 {
    // SAFETY: `info` describes `pixels`; the pixel buffer and bitmap info outlive this call.
    unsafe {
        StretchDIBits(
            hdc,
            destination[0],
            destination[1],
            destination[2],
            destination[3],
            0,
            0,
            width,
            height,
            pixels.as_ptr().cast(),
            info,
            DIB_RGB_COLORS,
            SRCCOPY,
        )
    }
}

#[allow(unsafe_code)]
fn end_page(hdc: HDC) -> i32 {
    // SAFETY: `hdc` is a valid printer device context owned by `PrintResources`.
    unsafe { EndPage(hdc) }
}

#[allow(unsafe_code)]
fn end_doc(hdc: HDC) -> i32 {
    // SAFETY: `hdc` is a valid printer device context owned by `PrintResources`.
    unsafe { EndDoc(hdc) }
}

struct PrinterGeometry {
    page: PageSpec,
    dpi: (f64, f64),
    offset_x: i32,
    offset_y: i32,
}

fn positive(value: i32, name: &str) -> Result<f64, PrintResult> {
    if value > 0 {
        Ok(f64::from(value))
    } else {
        Err(error(format!("GetDeviceCaps({name}) returned {value}")))
    }
}

fn printer_geometry(hdc: HDC) -> Result<PrinterGeometry, PrintResult> {
    let dpi_x = positive(device_caps(hdc, LOGPIXELSX as i32), "LOGPIXELSX")?;
    let dpi_y = positive(device_caps(hdc, LOGPIXELSY as i32), "LOGPIXELSY")?;
    let printable_width_px = device_caps(hdc, HORZRES as i32);
    let printable_height_px = device_caps(hdc, VERTRES as i32);
    let printable_width = positive(printable_width_px, "HORZRES")?;
    let printable_height = positive(printable_height_px, "VERTRES")?;
    let mut physical_width_px = device_caps(hdc, PHYSICALWIDTH as i32);
    let mut physical_height_px = device_caps(hdc, PHYSICALHEIGHT as i32);
    let mut offset_x = device_caps(hdc, PHYSICALOFFSETX as i32);
    let mut offset_y = device_caps(hdc, PHYSICALOFFSETY as i32);
    if physical_width_px < printable_width_px {
        physical_width_px = printable_width_px;
        offset_x = 0;
    }
    if physical_height_px < printable_height_px {
        physical_height_px = printable_height_px;
        offset_y = 0;
    }
    let physical_width = positive(physical_width_px, "PHYSICALWIDTH")?;
    let physical_height = positive(physical_height_px, "PHYSICALHEIGHT")?;
    if offset_x < 0 || offset_y < 0 {
        return Err(error("printer reported a negative printable-area offset"));
    }
    let right = physical_width - f64::from(offset_x) - printable_width;
    let bottom = physical_height - f64::from(offset_y) - printable_height;
    if right < 0.0 || bottom < 0.0 {
        return Err(error(
            "printer reported inconsistent printable-area geometry",
        ));
    }
    let points_x = 72.0 / dpi_x;
    let points_y = 72.0 / dpi_y;
    Ok(PrinterGeometry {
        page: PageSpec {
            width_pt: physical_width * points_x,
            height_pt: physical_height * points_y,
            margin_top_pt: f64::from(offset_y) * points_y,
            margin_bottom_pt: bottom * points_y,
            margin_left_pt: f64::from(offset_x) * points_x,
            margin_right_pt: right * points_x,
        },
        dpi: (dpi_x, dpi_y),
        offset_x,
        offset_y,
    })
}

struct Dib {
    info: BITMAPINFO,
    pixels: Vec<u8>,
}

fn make_dib(snapshot: &PrintSnapshot) -> Result<Dib, PrintResult> {
    let width = i32::try_from(snapshot.width).map_err(|_| error("image is too wide for a DIB"))?;
    let height =
        i32::try_from(snapshot.height).map_err(|_| error("image is too tall for a DIB"))?;
    if width <= 0 || height <= 0 {
        return Err(error("cannot print an empty image"));
    }
    let row_bytes = (snapshot.width as usize)
        .checked_mul(3)
        .ok_or_else(|| error("image row size overflow"))?;
    let stride = row_bytes
        .checked_add(3)
        .map(|value| value & !3)
        .ok_or_else(|| error("image row size overflow"))?;
    let pixel_len = stride
        .checked_mul(snapshot.height as usize)
        .ok_or_else(|| error("image buffer size overflow"))?;
    let source_len = row_bytes
        .checked_mul(snapshot.height as usize)
        .ok_or_else(|| error("image buffer size overflow"))?;
    if snapshot.rgb.len() != source_len {
        return Err(error("print snapshot has an invalid RGB buffer length"));
    }
    let mut pixels = vec![0; pixel_len];
    for (source, destination) in snapshot
        .rgb
        .chunks_exact(row_bytes)
        .zip(pixels.chunks_exact_mut(stride))
    {
        for x in 0..snapshot.width as usize {
            let offset = x * 3;
            destination[offset] = source[offset + 2];
            destination[offset + 1] = source[offset + 1];
            destination[offset + 2] = source[offset];
        }
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 24,
            biCompression: BI_RGB,
            biSizeImage: u32::try_from(pixels.len()).map_err(|_| error("DIB is too large"))?,
            ..Default::default()
        },
        ..Default::default()
    };
    Ok(Dib { info, pixels })
}

fn destination_rect(geometry: &PrinterGeometry, snapshot: &PrintSnapshot) -> [i32; 4] {
    let placement = layout_image(
        (snapshot.width, snapshot.height),
        snapshot.dpi,
        geometry.page,
    );
    let device_x =
        |points: f64| (points * geometry.dpi.0 / 72.0).round() as i32 - geometry.offset_x;
    let device_y =
        |points: f64| (points * geometry.dpi.1 / 72.0).round() as i32 - geometry.offset_y;
    let left = device_x(placement.x_pt);
    let right = device_x(placement.x_pt + placement.width_pt);
    let top = device_y(geometry.page.height_pt - placement.y_pt - placement.height_pt);
    let bottom = device_y(geometry.page.height_pt - placement.y_pt);
    [left, top, (right - left).max(1), (bottom - top).max(1)]
}

fn run_print(snapshot: &PrintSnapshot, title: &str) -> PrintResult {
    let mut dialog = PRINTDLGW {
        lStructSize: size_of::<PRINTDLGW>() as u32,
        Flags: PD_RETURNDC | PD_NOSELECTION | PD_NOPAGENUMS | PD_USEDEVMODECOPIESANDCOLLATE,
        ..Default::default()
    };
    let opened = open_dialog(&mut dialog);
    let resources = PrintResources::from_dialog(&dialog);
    if opened == 0 {
        let code = extended_error();
        return if code == 0 {
            PrintResult::Cancelled
        } else {
            error(format!("PrintDlgW error {code:#x}"))
        };
    }
    if resources.hdc.is_null() {
        return error("PrintDlgW returned no device context");
    }
    let geometry = match printer_geometry(resources.hdc) {
        Ok(geometry) => geometry,
        Err(result) => return result,
    };
    let dib = match make_dib(snapshot) {
        Ok(dib) => dib,
        Err(result) => return result,
    };
    let title_utf16: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    let info = DOCINFOW {
        cbSize: size_of::<DOCINFOW>() as i32,
        lpszDocName: title_utf16.as_ptr(),
        ..Default::default()
    };
    let doc = start_doc(resources.hdc, &info);
    if doc <= 0 {
        return error(format!("StartDocW error {doc}"));
    }
    let page = start_page(resources.hdc);
    if page <= 0 {
        end_doc(resources.hdc);
        return error(format!("StartPage error {page}"));
    }
    let mode = set_stretch_mode(resources.hdc);
    let blit = if mode == 0 {
        0
    } else {
        stretch_dib(
            resources.hdc,
            destination_rect(&geometry, snapshot),
            i32::try_from(snapshot.width).unwrap_or(i32::MAX),
            i32::try_from(snapshot.height).unwrap_or(i32::MAX),
            &dib.info,
            &dib.pixels,
        )
    };
    let page_end = end_page(resources.hdc);
    let doc_end = end_doc(resources.hdc);
    if mode == 0 {
        error("SetStretchBltMode failed")
    } else if blit <= 0 {
        error("StretchDIBits failed")
    } else if page_end <= 0 {
        error("EndPage failed")
    } else if doc_end <= 0 {
        error("EndDoc failed")
    } else {
        PrintResult::Sent
    }
}

pub(crate) fn print_document(
    snapshot: PrintSnapshot,
    title: String,
    ctx: egui::Context,
) -> Option<mpsc::Receiver<PrintResult>> {
    let (tx, rx) = mpsc::channel();
    let spawn_tx = tx.clone();
    let worker_ctx = ctx.clone();
    if let Err(spawn_error) = thread::Builder::new()
        .name("print-dialog".into())
        .spawn(move || {
            let _repaint = RepaintOnDrop(worker_ctx);
            let result = run_print(&snapshot, &title);
            let _ = spawn_tx.send(result);
        })
    {
        ctx.request_repaint();
        let _ = tx.send(error(i18n::error_message(&spawn_error)));
    }
    Some(rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dib_is_padded_top_down_bgr() {
        let snapshot = PrintSnapshot {
            width: 2,
            height: 2,
            rgb: vec![
                255, 0, 0, 0, 255, 0, // red, green
                0, 0, 255, 255, 255, 255, // blue, white
            ],
            dpi: (96.0, 96.0),
        };
        let dib = make_dib(&snapshot).unwrap();
        assert_eq!(dib.info.bmiHeader.biWidth, 2);
        assert_eq!(dib.info.bmiHeader.biHeight, -2);
        assert_eq!(dib.info.bmiHeader.biBitCount, 24);
        assert_eq!(
            dib.pixels,
            vec![
                0, 0, 255, 0, 255, 0, 0, 0, // red, green, padding
                255, 0, 0, 255, 255, 255, 0, 0, // blue, white, padding
            ]
        );
    }
}
