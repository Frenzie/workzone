//! The e-ink screen: the Linux framebuffer, mapped into memory, and the driver call that
//! makes the panel show what was drawn there. Drawing happens in whatever depth and rotation
//! the reader's own software left behind, so there is no mode to restore afterwards.

use super::logging;
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;

const FBIOGET_VSCREENINFO: u32 = 0x4600;
const FBIOGET_FSCREENINFO: u32 = 0x4602;
/// `_IOW('F', 0x2e, ...)` without the size of the update struct, which differs per driver.
const SEND_UPDATE: u32 = 0x4000_462e;
const HWTCON_WAIT_FOR_UPDATE_SUBMISSION: u32 = 0x4004_4637;

const UPDATE_MODE_PARTIAL: u32 = 0;
const UPDATE_MODE_FULL: u32 = 1;
const WAVEFORM_DU: u32 = 1;
const WAVEFORM_GC16: u32 = 2;
const WAVEFORM_GC16_FAST: u32 = 3;
const WAVEFORM_AUTO: u32 = 257;
const MXCFB_WAVEFORM_GLR16: u32 = 6;
const HWTCON_WAVEFORM_GLR16: u32 = 4;
const TEMP_USE_AMBIENT: u32 = 0x1000;
const TEMP_USE_AUTO: u32 = 0x1001;

#[repr(C)]
#[derive(Default)]
struct Bitfield {
    offset: u32,
    length: u32,
    msb_right: u32,
}

/// `struct fb_var_screeninfo`.
#[repr(C)]
#[derive(Default)]
struct VarScreenInfo {
    xres: u32,
    yres: u32,
    xres_virtual: u32,
    yres_virtual: u32,
    xoffset: u32,
    yoffset: u32,
    bits_per_pixel: u32,
    grayscale: u32,
    red: Bitfield,
    green: Bitfield,
    blue: Bitfield,
    transp: Bitfield,
    nonstd: u32,
    activate: u32,
    height: u32,
    width: u32,
    accel_flags: u32,
    timings: [u32; 7],
    sync: u32,
    vmode: u32,
    rotate: u32,
    colorspace: u32,
    reserved: [u32; 4],
}

/// `struct fb_fix_screeninfo`.
#[repr(C)]
#[derive(Default)]
struct FixScreenInfo {
    id: [u8; 16],
    smem_start: libc::c_ulong,
    smem_len: u32,
    kind: u32,
    type_aux: u32,
    visual: u32,
    xpanstep: u16,
    ypanstep: u16,
    ywrapstep: u16,
    line_length: u32,
    mmio_start: libc::c_ulong,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}

/// The kinds of screen update, slowest and cleanest last.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Update {
    /// Whatever the driver thinks fits the pixels that changed.
    Partial,
    /// Clean grays for a page of text, without a flash.
    Page,
    /// A flash that clears ghosting.
    Full,
}

/// The picture, which is drawn turned into the framebuffer.
pub struct Panel {
    /// `None` for a screen in memory, which is how this runs on a desktop.
    pub fb: Option<File>,
    /// Rows of `stride` bytes.
    pixels: &'static mut [u8],
    pub width: usize,
    pub height: usize,
    stride: usize,
    bpp: usize,
    /// The framebuffer's rotation, which stays as the reader's software left it.
    pub rotation: u32,
    /// Quarter turns clockwise at which the picture is drawn into the framebuffer.
    pub turns: u32,
    pub kindle: bool,
    /// The sizes of the update structs the driver may take. A kernel refuses the ones that
    /// are not its own, so they are tried in turn until one is taken.
    sizes: &'static [u32],
    marker: u32,
}

impl Panel {
    /// Opens the reader's screen, or a screen in memory of the size in `WORKSHOP_EINK_SIZE`
    /// (such as `1072x1448`). The picture is turned to be wider than high, or as
    /// `WORKSHOP_EINK_ROTATION` says.
    pub fn open() -> io::Result<Panel> {
        let mut panel = match std::env::var("WORKSHOP_EINK_SIZE") {
            Ok(size) => {
                let (width, height) = size
                    .split_once('x')
                    .and_then(|(width, height)| Some((width.parse().ok()?, height.parse().ok()?)))
                    .ok_or_else(|| io::Error::other("WORKSHOP_EINK_SIZE must look like 1072x1448"))?;
                Panel::in_memory(width, height)
            }
            Err(_) => Panel::framebuffer()?,
        };
        let turns = std::env::var("WORKSHOP_EINK_ROTATION").ok().and_then(|turns| turns.parse().ok());
        panel.turns = turns.filter(|turns| *turns < 4).unwrap_or((panel.width < panel.height) as u32);
        Ok(panel)
    }

    pub fn in_memory(width: usize, height: usize) -> Panel {
        Panel { fb: None, pixels: vec![255; width * height].leak(), width, height, stride: width, bpp: 8, rotation: 0, turns: 0, kindle: false, sizes: &[], marker: 0 }
    }

    fn framebuffer() -> io::Result<Panel> {
        let fb = File::options().read(true).write(true).open("/dev/fb0")?;
        let mut var = VarScreenInfo::default();
        let mut fix = FixScreenInfo::default();
        // SAFETY: both calls fill a struct of the layout the kernel defines for them.
        let result = unsafe { libc::ioctl(fb.as_raw_fd(), FBIOGET_VSCREENINFO as _, &mut var) | libc::ioctl(fb.as_raw_fd(), FBIOGET_FSCREENINFO as _, &mut fix) };
        if result != 0 {
            return Err(io::Error::last_os_error());
        }
        let id = String::from_utf8_lossy(&fix.id).trim_end_matches('\0').to_owned();
        // A Kindle names its driver as a Kobo does, and takes other structs.
        let kindle = std::path::Path::new("/proc/usid").exists();
        let sizes: &[u32] = match id.as_str() {
            _ if kindle => &[0x48, 0x50, 0x58, 0x60],
            "hwtcon" => &[0x24],
            "mxc_epdc_fb" => &[0x48],
            _ => return Err(io::Error::other(format!("unsupported e-ink driver: {id}"))),
        };
        let layout_known = match var.bits_per_pixel {
            8 | 32 => true,
            16 => var.red.offset == 11,
            _ => false,
        };
        let mapped = fix.smem_len as usize;
        if !layout_known || mapped < fix.line_length as usize * var.yres as usize {
            return Err(io::Error::other(format!("unsupported framebuffer: {} bits per pixel, {mapped} bytes", var.bits_per_pixel)));
        }
        // SAFETY: maps the whole framebuffer, for as long as the program runs.
        let pixels = unsafe { libc::mmap(std::ptr::null_mut(), mapped, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fb.as_raw_fd(), 0) };
        if pixels == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        eprintln!("workshop: {id}, {}x{} at {} bpp, rotation {}", var.xres, var.yres, var.bits_per_pixel, var.rotate);
        // SAFETY: the mapping is that long, and nothing else refers to it.
        let pixels = unsafe { std::slice::from_raw_parts_mut(pixels.cast::<u8>(), mapped) };
        pixels.fill(255);
        Ok(Panel {
            fb: Some(fb),
            pixels,
            width: var.xres as usize,
            height: var.yres as usize,
            stride: fix.line_length as usize,
            bpp: var.bits_per_pixel as usize,
            rotation: var.rotate,
            turns: 0,
            kindle,
            sizes,
            marker: 0,
        })
    }

    /// The picture's width and height.
    pub fn size(&self) -> (usize, usize) {
        if self.turns % 2 == 1 {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }

    /// Where in `pixels` a pixel of the picture is.
    fn at(&self, x: usize, y: usize) -> usize {
        let (x, y) = match self.turns {
            1 => (self.width - 1 - y, x),
            2 => (self.width - 1 - x, self.height - 1 - y),
            3 => (y, self.height - 1 - x),
            _ => (x, y),
        };
        y * self.stride + x * self.bpp / 8
    }

    pub fn put(&mut self, x: usize, y: usize, grey: u8) {
        let at = self.at(x, y);
        match self.bpp {
            8 => self.pixels[at] = grey,
            16 => {
                let grey = grey as u16;
                self.pixels[at..at + 2].copy_from_slice(&(grey >> 3 << 11 | grey >> 2 << 5 | grey >> 3).to_ne_bytes());
            }
            _ => self.pixels[at..at + 4].copy_from_slice(&[grey, grey, grey, 255]),
        }
    }

    /// Draws a character of the 8x16 font, `scale` pixels to each of its pixels.
    pub fn blit(&mut self, x: usize, y: usize, scale: usize, glyph: [u8; 16], fg: u8, bg: u8) {
        for py in 0..16 * scale {
            for px in 0..8 * scale {
                let on = glyph[py / scale] & (0x80 >> (px / scale)) != 0;
                self.put(x + px, y + py, if on { fg } else { bg });
            }
        }
    }

    /// Makes the panel show the given part of the picture. The details follow what KOReader
    /// and FBInk found the readers' own software to do.
    pub fn refresh(&mut self, x: usize, y: usize, width: usize, height: usize, update: Update) {
        let (left, top, width, height) = match self.turns {
            1 => (self.width - y - height, x, height, width),
            2 => (self.width - x - width, self.height - y - height, width, height),
            3 => (y, self.height - x - width, height, width),
            _ => (x, y, width, height),
        };
        if logging() {
            eprintln!("workshop: {update:?} {width}x{height} at {left},{top}");
        }
        let Some(fb) = self.fb.as_ref().map(|fb| fb.as_raw_fd()) else {
            if let Ok(path) = std::env::var("WORKSHOP_EINK_DUMP") {
                if let Err(error) = self.dump(&path) {
                    eprintln!("workshop: could not write {path}: {error}");
                }
            }
            return;
        };
        // hwtcon sometimes cuts a region a pixel short, so it gets a coarser grid.
        let grid = if self.sizes == [0x24] { 16 } else { 1 };
        let right = (left + width).next_multiple_of(grid).min(self.width);
        let bottom = (top + height).next_multiple_of(grid).min(self.height);
        let (left, top) = (left / grid * grid, top / grid * grid);
        // Some kernels crash on degenerate regions.
        if right - left <= 1 || bottom - top <= 1 {
            return;
        }
        self.marker = self.marker.wrapping_add(1).max(1);
        loop {
            let size = self.sizes[0];
            let (waveform, mode) = match (update, self.kindle, size) {
                (Update::Full, ..) => (WAVEFORM_GC16, UPDATE_MODE_FULL),
                // Here the page waveform is a full update too, though it does not flash.
                (Update::Page, false, 0x24) => (HWTCON_WAVEFORM_GLR16, UPDATE_MODE_FULL),
                (Update::Page, false, _) => (MXCFB_WAVEFORM_GLR16, UPDATE_MODE_PARTIAL),
                _ => (WAVEFORM_AUTO, UPDATE_MODE_PARTIAL),
            };
            // Every driver's update struct is 32-bit words and starts with these. What is not
            // set below stays zero: flags, dithering, the alternative buffer of seven words.
            let mut data = [0u32; 24];
            data[..7].copy_from_slice(&[top as u32, left as u32, (right - left) as u32, (bottom - top) as u32, waveform, mode, self.marker]);
            match (self.kindle, size) {
                // Kobo's `hwtcon_update_data`. The write powers the panel's controller up
                // ahead of the update.
                (false, 0x24) => drop(std::fs::write("/proc/hwtcon/cmd", "fiti_power 1")),
                // Kobo's `mxcfb_update_data` since the Mark 7 boards goes on with a
                // temperature. The write is for the boards that have this switch.
                (false, _) => {
                    let _ = std::fs::write("/sys/class/graphics/fb0/power_state", "1,0");
                    data[7] = TEMP_USE_AMBIENT;
                }
                // Kindle Touch to Oasis 1: the waveforms to pick from for black-and-white and
                // for gray content, then the temperature.
                (true, 0x48) => data[7..10].copy_from_slice(&[WAVEFORM_DU, WAVEFORM_GC16_FAST, TEMP_USE_AUTO]),
                // MediaTek Kindles, the Paperwhite 5 and later: as Kobo's, and after the
                // buffer two words of swipe data and then the two waveforms.
                (true, 0x60) => {
                    data[7] = TEMP_USE_AMBIENT;
                    data[20..22].copy_from_slice(&[WAVEFORM_DU, WAVEFORM_GC16]);
                }
                // Paperwhite 4 and Basic 3 (0x50), Oasis 2 and 3 (0x58): as Kobo's, and the
                // two waveforms after the buffer.
                (true, _) => {
                    data[7] = TEMP_USE_AMBIENT;
                    data[18..20].copy_from_slice(&[WAVEFORM_DU, WAVEFORM_GC16]);
                }
            }
            // SAFETY: the request holds the size of the struct the driver reads, and `data`
            // is longer.
            if unsafe { libc::ioctl(fb, (SEND_UPDATE | size << 16) as _, &data) } == 0 {
                self.sizes = &self.sizes[..1];
                if size == 0x24 {
                    // SAFETY: the driver reads the marker, one word.
                    unsafe { libc::ioctl(fb, HWTCON_WAIT_FOR_UPDATE_SUBMISSION as _, &self.marker) };
                }
                return;
            }
            if self.sizes.len() == 1 {
                eprintln!("workshop: screen refresh failed: {}", io::Error::last_os_error());
                return;
            }
            self.sizes = &self.sizes[1..];
        }
    }

    /// Saves the picture as it would appear on the reader.
    fn dump(&self, path: &str) -> Result<(), png::EncodingError> {
        let (width, height) = self.size();
        let image: Vec<u8> = (0..width * height).map(|i| self.pixels[self.at(i % width, i / width)]).collect();
        let mut encoder = png::Encoder::new(io::BufWriter::new(File::create(path)?), width as u32, height as u32);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.write_header()?.write_image_data(&image)
    }
}
