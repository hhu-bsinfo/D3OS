/* ╔═════════════════════════════════════════════════════════════════════════╗
   ║ Application: dmesg                                                      ║
   ╟─────────────────────────────────────────────────────────────────────────╢
   ║ Prints the kernel log (all kernel messages since boot, or the newest    ║
   ║ ones if the kernel log ran over) in the terminal.                       ║
   ║                                                                         ║
   ║ The output stops after each full screen:                                ║
   ║   - space     print the next screen                                     ║
   ║   - q / ESC   quit                                                      ║
   ╟─────────────────────────────────────────────────────────────────────────╢
   ║ Author: Michael Schoettner, Univ. Duesseldorf, 04.12.2026               ║
   ╚═════════════════════════════════════════════════════════════════════════╝
*/
#![no_std]

extern crate alloc;

use alloc::string::String;
use alloc::vec;
use concurrent::thread;
use graphic::lfb::{DEFAULT_CHAR_HEIGHT, DEFAULT_CHAR_WIDTH};
use logger::read_kernel_log;
#[allow(unused_imports, reason = "contains global_allocator")]
use runtime::*;
use syscall::{SystemCall, syscall};
use terminal::read::read_fluid;
use terminal::{DecodedKey, print, println};

/// Buffer size, same as the size of the kernel log (KERNEL_LOG_SIZE in log_screen.rs)
const BUFFER_SIZE: usize = 64 * 1024;

/// Rows of the terminal emulator not available for text (status bar)
const STATUS_ROWS: usize = 1;

/// Prompt shown after each full screen
const PROMPT: &str = "\x1b[7m-- more (space: next screen, q: quit) --\x1b[0m";

#[unsafe(no_mangle)]
pub fn main() {
    let mut buffer = vec![0u8; BUFFER_SIZE];

    let len = match read_kernel_log(&mut buffer) {
        Ok(len) => len,
        Err(errno) => {
            println!("dmesg: cannot read kernel log: {:?}", errno);
            return;
        }
    };

    // Messages are UTF-8; replace broken chars instead of failing
    let text = String::from_utf8_lossy(&buffer[..len]);

    let (columns, rows) = text_screen_size();
    let lines_per_screen = rows.saturating_sub(1).max(1); // Last row is for the prompt
    let mut used_rows = 0;

    for line in text.split_inclusive('\n') {
        // A long line wraps and needs several rows on the screen
        let line_rows = visible_len(line).div_ceil(columns).max(1);

        if used_rows > 0 && used_rows + line_rows > lines_per_screen {
            if !wait_for_next_screen() {
                return;
            }
            used_rows = 0;
        }

        print!("{}", line);
        used_rows += line_rows;
    }
}

/// Size of the text area of the terminal in characters (columns, rows).
fn text_screen_size() -> (usize, usize) {
    let resolution = syscall(SystemCall::GetGraphicResolution, &[]).unwrap_or(0);
    let width = (resolution >> 32) as u32;
    let height = resolution as u32;

    let columns = (width / DEFAULT_CHAR_WIDTH) as usize;
    let rows = ((height / DEFAULT_CHAR_HEIGHT) as usize).saturating_sub(STATUS_ROWS);

    // Fallback, if the resolution is not available
    if columns == 0 || rows == 0 { (80, 24) } else { (columns, rows) }
}

/// Number of characters of `line` that take space on the screen
/// (without the newline and without ANSI escape sequences "\x1b[ ... <letter>").
fn visible_len(line: &str) -> usize {
    let mut count = 0;
    let mut in_escape = false;

    for c in line.chars() {
        if in_escape {
            // A letter ends the escape sequence
            if c.is_ascii_alphabetic() {
                in_escape = false;
            }
        } else if c == '\x1b' {
            in_escape = true;
        } else if c != '\n' {
            count += 1;
        }
    }

    count
}

/// Show the prompt and wait for a key. \
/// Returns `true` for space (next screen), `false` for q or ESC (quit).
fn wait_for_next_screen() -> bool {
    print!("{}", PROMPT);

    let next = loop {
        match read_fluid() {
            Some(DecodedKey::Unicode(' ')) => break true,
            Some(DecodedKey::Unicode('q')) | Some(DecodedKey::Unicode('\u{1b}')) => break false,
            // Other keys are ignored; no key yet: give the CPU to other threads
            Some(_) => {}
            None => thread::sleep(10),
        }
    };

    // Remove the prompt: erase the whole line, cursor back to column 0
    print!("\x1b[2K\x1b[0G");
    next
}
