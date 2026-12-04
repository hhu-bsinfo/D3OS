/* ╔═════════════════════════════════════════════════════════════════════════╗
   ║ Module: log_screen                                                      ║
   ╟─────────────────────────────────────────────────────────────────────────╢
   ║ Kernel log (in memory). The log is printed on the screen until the      ║
   ║ terminal  is initialized.                                               ║
   ║                                                                         ║
   ║ Every log message is stored in a static ring buffer (the kernel log),   ║
   ║ from the first message until shutdown. When the buffer is full, the     ║
   ║ oldest messages are overwritten.                                        ║
   ║                                                                         ║
   ║ During boot the messages are also printed on the framebuffer. This is   ║
   ║ switched off by `disable` when the terminal takes over the screen.      ║
   ║                                                                         ║
   ║ Public functions:                                                       ║
   ║   - init       start screen output on the given framebuffer             ║
   ║   - pause      stop screen output temporarily (fb not mapped)           ║
   ║   - resume     continue screen output after `pause`                     ║
   ║   - disable    stop screen output for good (terminal takes over)        ║
   ║   - write_str  store a string in the kernel log and print it on the     ║
   ║                screen, if active (called by the logger)                 ║
   ║   - read       copy the kernel log into a buffer                        ║
   ╟─────────────────────────────────────────────────────────────────────────╢
   ║ Author: Michael Schoettner, Univ. Duesseldorf, 03.12.2026               ║
   ╚═════════════════════════════════════════════════════════════════════════╝
*/
use graphic::color::{self, Color};
use graphic::lfb::{DEFAULT_CHAR_HEIGHT, DEFAULT_CHAR_WIDTH, LFB};
use spin::Mutex;
use x86_64::instructions::interrupts;

const DEFAULT_FG: Color = color::WHITE;
const BG: Color = color::BLACK;

/// Size of the kernel log in bytes (static, in .bss)
const KERNEL_LOG_SIZE: usize = 64 * 1024;

/// Kernel log: all messages since boot (newest ones, if it ran over)
static KERNEL_LOG: Mutex<KernelLog> = Mutex::new(KernelLog::new());

/// Screen output during boot; `None` before `init` and after `disable`
static SCREEN: Mutex<Option<State>> = Mutex::new(None);

/// Ring buffer holding the kernel log
struct KernelLog {
    buffer: [u8; KERNEL_LOG_SIZE],
    head: usize, // Next write position
    len: usize,  // Number of valid bytes (at most KERNEL_LOG_SIZE)
}

/// State of the screen logger
struct State {
    lfb: LFB,
    columns: u32,    // Resolution in chars
    rows: u32,       
    col: u32,        // Cursor position 
    row: u32,       
    fg: Color,       // forground color
    paused: bool,    // framebuffer currently not accessible
    in_escape: bool, // inside an escape sequence "\x1b[ ... m"
    code: u32,       // number read so far in the escape sequence
}

/// Start printing log messages on the framebuffer at `buffer` and clear the screen.
pub fn init(buffer: *mut u8, pitch: u32, width: u32, height: u32, bpp: u8) {
    let lfb = LFB::new(buffer, pitch, width, height, bpp);
    lfb.clear();

    *SCREEN.lock() = Some(State {
        lfb,
        columns: width / DEFAULT_CHAR_WIDTH,
        rows: height / DEFAULT_CHAR_HEIGHT,
        col: 0,
        row: 0,
        fg: DEFAULT_FG,
        paused: false,
        in_escape: false,
        code: 0,
    });
}

/// Stop printing temporarily, e.g. while the framebuffer is not mapped.
/// Messages are still stored in the kernel log.
pub fn pause() {
    if let Some(state) = SCREEN.lock().as_mut() {
        state.paused = true;
    }
}

/// Continue printing after `pause`.
pub fn resume() {
    if let Some(state) = SCREEN.lock().as_mut() {
        state.paused = false;
    }
}

/// Stop printing for good (the terminal or window manager takes over the screen).
/// Messages are still stored in the kernel log.
pub fn disable() {
    *SCREEN.lock() = None;
}

/// Store `string` in the kernel log and print it on the screen, if the screen output is active.
pub fn write_str(string: &str) {
    // Kernel log: with interrupts off, an interrupt handler on this core can
    // never wait for the lock we hold; other cores just wait briefly
    interrupts::without_interrupts(|| {
        KERNEL_LOG.lock().write(string.as_bytes());
    });

    // Screen: try_lock, never block in the logger (e.g. if an interrupt logs while we print)
    if let Some(mut guard) = SCREEN.try_lock() {
        if let Some(state) = guard.as_mut() {
            if !state.paused {
                for c in string.chars() {
                    state.put_char(c);
                }
            }
        }
    }
}

/// Copy the kernel log (oldest to newest, including ANSI color codes) into `buf`.
/// If `buf` is too small, the newest part is copied. 
/// Returns the number of bytes written to `buf`.
pub fn read(buf: &mut [u8]) -> usize {
    interrupts::without_interrupts(|| KERNEL_LOG.lock().read(buf))
}

impl KernelLog {
    const fn new() -> Self {
        Self { buffer: [0; KERNEL_LOG_SIZE], head: 0, len: 0 }
    }

    /// Append `bytes`; if the buffer is full, the oldest bytes are overwritten.
    fn write(&mut self, bytes: &[u8]) {
        // Only the last KERNEL_LOG_SIZE bytes can be kept
        let bytes = &bytes[bytes.len().saturating_sub(KERNEL_LOG_SIZE)..];

        // Copy in up to two parts: up to the end of the buffer, then from the start
        let first = bytes.len().min(KERNEL_LOG_SIZE - self.head);
        self.buffer[self.head..self.head + first].copy_from_slice(&bytes[..first]);
        self.buffer[..bytes.len() - first].copy_from_slice(&bytes[first..]);

        self.head = (self.head + bytes.len()) % KERNEL_LOG_SIZE;
        self.len = (self.len + bytes.len()).min(KERNEL_LOG_SIZE);
    }

    /// Copy the newest `buf.len()` bytes (or everything) into `buf`, oldest first.
    fn read(&self, buf: &mut [u8]) -> usize {
        let count = self.len.min(buf.len());
        let start = (self.head + KERNEL_LOG_SIZE - count) % KERNEL_LOG_SIZE;

        // Copy in up to two parts: up to the end of the buffer, then from the start
        let first = count.min(KERNEL_LOG_SIZE - start);
        buf[..first].copy_from_slice(&self.buffer[start..start + first]);
        buf[first..count].copy_from_slice(&self.buffer[..count - first]);

        // If older bytes were lost (overwritten or not copied), the first line
        // is cut off (maybe even inside a UTF-8 char): drop it up to the first '\n'
        if count < self.len || self.len == KERNEL_LOG_SIZE {
            if let Some(newline) = buf[..count].iter().position(|&b| b == b'\n') {
                buf.copy_within(newline + 1..count, 0);
                return count - newline - 1;
            }
        }

        count
    }
}

impl State {
    /// Print one character, handling control characters and ANSI color codes.
    fn put_char(&mut self, c: char) {
        // Inside "\x1b[<number>m": collect the number, apply it at 'm'
        if self.in_escape {
            match c {
                '[' => {}
                '0'..='9' => self.code = self.code * 10 + (c as u32 - '0' as u32),
                ';' => self.code = 0,
                'm' => {
                    if let Some(fg) = ansi_foreground(self.code) {
                        self.fg = fg;
                    }
                    self.in_escape = false;
                }
                // Any other command letter ends the sequence (ignored)
                _ => self.in_escape = false,
            }
            return;
        }

        match c {
            '\x1b' => {
                self.in_escape = true;
                self.code = 0;
            }
            '\n' => self.new_line(),
            '\r' => self.col = 0,
            '\t' => {
                // Fill up to the next multiple of 8 columns
                let next = (self.col / 8 + 1) * 8;
                while self.col < next && self.col < self.columns {
                    self.put_char(' ');
                }
            }
            _ => {
                let x = self.col * DEFAULT_CHAR_WIDTH;
                let y = self.row * DEFAULT_CHAR_HEIGHT;
                self.lfb.draw_char(x, y, self.fg, BG, c);
                self.col += 1;
                // Wrap long lines
                if self.col >= self.columns {
                    self.new_line();
                }
            }
        }
    }

    /// Move the cursor to the start of the next line, scrolling at the bottom.
    fn new_line(&mut self) {
        self.col = 0;
        if self.row + 1 < self.rows {
            self.row += 1;
        } else {
            // Last line reached: move everything up by one text line
            self.lfb.scroll_up(DEFAULT_CHAR_HEIGHT);
        }
    }
}

/// Map an ANSI SGR foreground code to a color (0 and 39 = default color).
fn ansi_foreground(code: u32) -> Option<Color> {
    let base = match code {
        30 | 90 => color::BLACK,
        31 | 91 => color::RED,
        32 | 92 => color::GREEN,
        33 | 93 => color::YELLOW,
        34 | 94 => color::BLUE,
        35 | 95 => color::MAGENTA,
        36 | 96 => color::CYAN,
        37 | 97 => color::WHITE,
        39 | 0 => return Some(DEFAULT_FG),
        _ => return None,
    };
    // Codes 90..97 are the bright variants
    Some(if code >= 90 { base.bright() } else { base })
}
