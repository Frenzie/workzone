//! Reads the Linux input devices of an e-reader: its touch screen, of which only the first
//! finger is followed, and its buttons.

use super::logging;
use crate::term::MouseKind;
use std::fs::File;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::time::Duration;

/// Asks for an axis's range; the axis number is added to it.
const EVIOCGABS: u32 = 0x8018_4540;
const EVIOCGRAB: u32 = 0x4004_4590;
/// The size of the kernel's `struct input_event`: a time, then type, code and value.
const INPUT_EVENT: usize = 2 * size_of::<libc::c_long>() + 8;

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const SYN_REPORT: u16 = 0;
const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_PRESSURE: u16 = 0x18;
const ABS_MT_SLOT: u16 = 0x2f;
const ABS_MT_TOUCH_MAJOR: u16 = 0x30;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;
const BTN_TOUCH: u16 = 0x14a;
/// The sleep cover closing: `KEY_F1` on most Kobos, `KEY_H` on the Elipsa.
pub const KEY_F1: u16 = 59;
pub const KEY_H: u16 = 35;
pub const KEY_PAGEUP: u16 = 104;
pub const KEY_PAGEDOWN: u16 = 109;
pub const KEY_POWER: u16 = 116;
/// Kobo's page buttons.
pub const KEY_PAGE_BACK: u16 = 193;
pub const KEY_PAGE_FORWARD: u16 = 194;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    /// A finger going down, moving and lifting, in the touch screen's own coordinates.
    Touch(MouseKind, i32, i32),
    /// A key going down.
    Button(u16),
}

/// Follows one contact through the multitouch protocols the readers' drivers use: slots where
/// lifting is tracking ID -1, drivers without slots where lifting is `BTN_TOUCH` 0 or
/// touch-major 0, and single-touch `ABS_X`/`ABS_Y` with pressure.
#[derive(Default)]
struct Decoder {
    uses_slots: bool,
    /// The slot, or without slots the tracking ID, that following positions belong to.
    current: i32,
    primary: Option<i32>,
    x: i32,
    y: i32,
    moved: bool,
    lifted: bool,
    down: bool,
}

impl Decoder {
    fn follows_current(&mut self) -> bool {
        *self.primary.get_or_insert(self.current) == self.current
    }

    fn feed(&mut self, kind: u16, code: u16, value: i32) -> Option<Input> {
        match (kind, code) {
            (EV_ABS, ABS_MT_SLOT) => {
                self.uses_slots = true;
                self.current = value;
            }
            (EV_ABS, ABS_MT_TRACKING_ID) => {
                if value < 0 {
                    if self.primary == Some(self.current) {
                        self.lifted = true;
                    }
                } else if !self.uses_slots {
                    self.current = value;
                }
            }
            (EV_ABS, ABS_MT_POSITION_X | ABS_X) => {
                if self.follows_current() {
                    self.x = value;
                    self.moved = true;
                }
            }
            (EV_ABS, ABS_MT_POSITION_Y | ABS_Y) => {
                if self.follows_current() {
                    self.y = value;
                    self.moved = true;
                }
            }
            (EV_ABS, ABS_MT_TOUCH_MAJOR | ABS_PRESSURE) => {
                if value == 0 && self.primary == Some(self.current) {
                    self.lifted = true;
                }
            }
            (EV_KEY, BTN_TOUCH) => {
                if value == 0 {
                    self.lifted = true;
                }
            }
            (EV_KEY, _) if value == 1 => return Some(Input::Button(code)),
            (EV_SYN, SYN_REPORT) => return self.report(),
            _ => {}
        }
        None
    }

    fn report(&mut self) -> Option<Input> {
        let moved = std::mem::take(&mut self.moved);
        if std::mem::take(&mut self.lifted) {
            self.primary = None;
            if !self.uses_slots {
                self.current = 0;
            }
            return std::mem::take(&mut self.down).then_some(Input::Touch(MouseKind::Up, self.x, self.y));
        }
        if !moved {
            return None;
        }
        let kind = if self.down { MouseKind::Drag } else { MouseKind::Down };
        self.down = true;
        Some(Input::Touch(kind, self.x, self.y))
    }
}

pub struct Device {
    file: File,
    name: String,
    /// The largest touch coordinates; 0 for a device that is not a touch screen.
    max: (i32, i32),
    decoder: Decoder,
}

/// Opens every input device: the touch screen, and the ones with the buttons.
pub fn open() -> Vec<Device> {
    let mut paths: Vec<_> = std::fs::read_dir("/dev/input").into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    paths.sort();
    let mut devices = Vec::new();
    for path in paths {
        let event = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let Some(file) = event.starts_with("event").then(|| File::options().read(true).custom_flags(libc::O_NONBLOCK).open(&path).ok()).flatten() else {
            continue;
        };
        let maximum = |axis: u16| {
            let mut info = [0i32; 6];
            // SAFETY: EVIOCGABS fills a `struct input_absinfo`, which is six integers.
            unsafe { libc::ioctl(file.as_raw_fd(), (EVIOCGABS + axis as u32) as _, &mut info) };
            info[2]
        };
        let max = (maximum(ABS_MT_POSITION_X), maximum(ABS_MT_POSITION_Y));
        // A Kindle's own software keeps running, and must not see what is meant for us.
        // SAFETY: EVIOCGRAB takes an integer.
        unsafe { libc::ioctl(file.as_raw_fd(), EVIOCGRAB as _, 1) };
        let name = std::fs::read_to_string(format!("/sys/class/input/{event}/device/name")).map_or_else(|_| event.clone(), |name| name.trim().to_owned());
        if logging() {
            eprintln!("workshop: input {event} \"{name}\", touch range {}x{}", max.0, max.1);
        }
        devices.push(Device { file, name, max, decoder: Decoder::default() });
    }
    devices
}

/// Waits up to `timeout` for the devices to report something. Each touch comes with the
/// largest coordinates of its touch screen.
pub fn wait(devices: &mut [Device], timeout: Duration) -> Vec<(Input, (i32, i32))> {
    let mut fds: Vec<_> = devices.iter().map(|device| libc::pollfd { fd: device.file.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect();
    // SAFETY: `fds` is a live array of the length given.
    unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, timeout.as_millis() as i32) };
    let mut inputs = Vec::new();
    for device in devices {
        let mut raw = [0u8; 32 * INPUT_EVENT];
        while let Ok(length @ 1..) = (&device.file).read(&mut raw) {
            for event in raw[..length].chunks_exact(INPUT_EVENT) {
                let event = &event[INPUT_EVENT - 8..];
                let kind = u16::from_ne_bytes([event[0], event[1]]);
                let code = u16::from_ne_bytes([event[2], event[3]]);
                let value = i32::from_ne_bytes([event[4], event[5], event[6], event[7]]);
                // Other devices with axes are motion sensors.
                if kind == EV_ABS && device.max.0 <= 0 {
                    continue;
                }
                let input = device.decoder.feed(kind, code, value);
                if logging() {
                    eprintln!("workshop: {} {kind} {code:#x} {value} {input:?}", device.name);
                }
                inputs.extend(input.map(|input| (input, device.max)));
            }
        }
    }
    inputs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_first_finger() {
        let mut decoder = Decoder::default();
        let events = [
            (EV_ABS, ABS_MT_SLOT, 0),
            (EV_ABS, ABS_MT_TRACKING_ID, 7),
            (EV_ABS, ABS_MT_POSITION_X, 100),
            (EV_ABS, ABS_MT_POSITION_Y, 200),
            (EV_SYN, SYN_REPORT, 0),
            (EV_ABS, ABS_MT_SLOT, 1),
            (EV_ABS, ABS_MT_TRACKING_ID, 8),
            (EV_ABS, ABS_MT_POSITION_X, 900),
            (EV_ABS, ABS_MT_POSITION_Y, 900),
            (EV_SYN, SYN_REPORT, 0),
            (EV_ABS, ABS_MT_SLOT, 0),
            (EV_ABS, ABS_MT_POSITION_Y, 260),
            (EV_SYN, SYN_REPORT, 0),
            (EV_ABS, ABS_MT_SLOT, 1),
            (EV_ABS, ABS_MT_TRACKING_ID, -1),
            (EV_SYN, SYN_REPORT, 0),
            (EV_ABS, ABS_MT_SLOT, 0),
            (EV_ABS, ABS_MT_TRACKING_ID, -1),
            (EV_SYN, SYN_REPORT, 0),
            (EV_KEY, KEY_POWER, 1),
        ];
        let inputs: Vec<Input> = events.iter().filter_map(|&(kind, code, value)| decoder.feed(kind, code, value)).collect();
        assert_eq!(inputs, [Input::Touch(MouseKind::Down, 100, 200), Input::Touch(MouseKind::Drag, 100, 260), Input::Touch(MouseKind::Up, 100, 260), Input::Button(KEY_POWER)]);
    }
}
