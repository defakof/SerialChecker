use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::System::Console::{
    GetConsoleMode, GetConsoleScreenBufferInfo, GetStdHandle, SetConsoleMode,
    SetConsoleScreenBufferSize, SetConsoleWindowInfo, CONSOLE_SCREEN_BUFFER_INFO, COORD,
    ENABLE_VIRTUAL_TERMINAL_PROCESSING, SMALL_RECT, STD_OUTPUT_HANDLE,
};

/// Resize and clear the console right before rendering content.
pub fn prepare_for_render(content: &str) {
    if std::env::var_os("WT_SESSION").is_none() {
        resize_to_fit(content);
    }
    clear_scrollback_and_screen();
}

/// Resize the console window so the given content fits without scrolling.
/// Does nothing if stdout is not a real console (e.g. piped to a file).
fn resize_to_fit(content: &str) {
    let cols = content
        .lines()
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(80)
        + 2;
    let rows = content.lines().count() + 4; // +4 for the pause prompt and breathing room

    let cols = cols.clamp(60, 300) as i16;
    let rows = rows.clamp(10, 9999) as i16;

    unsafe {
        let handle = GetStdHandle(STD_OUTPUT_HANDLE);
        if handle == INVALID_HANDLE_VALUE || handle == 0 as _ {
            return;
        }

        // Check it's actually a console, not a pipe
        let mut mode = 0u32;
        if GetConsoleMode(handle, &mut mode) == 0 {
            return;
        }

        let mut info: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
        if GetConsoleScreenBufferInfo(handle, &mut info) == 0 {
            return;
        }

        // Setting buffer == window on both axes removes scrollbars entirely.
        let cur_win_cols = info.srWindow.Right - info.srWindow.Left + 1;
        let cur_win_rows = info.srWindow.Bottom - info.srWindow.Top + 1;
        let buf = COORD { X: cols, Y: rows };
        let win = SMALL_RECT {
            Left: 0,
            Top: 0,
            Right: cols - 1,
            Bottom: rows - 1,
        };

        if cols > cur_win_cols || rows > cur_win_rows {
            // Growing: buffer must be enlarged before the window can expand into it
            SetConsoleScreenBufferSize(handle, buf);
            SetConsoleWindowInfo(handle, 1, &win);
        } else {
            // Shrinking: window must shrink first so buffer can follow
            SetConsoleWindowInfo(handle, 1, &win);
            SetConsoleScreenBufferSize(handle, buf);
        }
    }
}

/// Move into the alternate screen, then clear both scrollback and the visible screen.
fn clear_scrollback_and_screen() {
    use std::io::{self, Write};

    unsafe {
        let handle = GetStdHandle(STD_OUTPUT_HANDLE);
        if handle == INVALID_HANDLE_VALUE || handle == 0 as _ {
            return;
        }

        let mut mode = 0u32;
        if GetConsoleMode(handle, &mut mode) == 0 {
            return;
        }

        if SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) == 0 {
            return;
        }
    }

    let mut stdout = io::stdout().lock();
    let _ = stdout.write_all(b"\x1b[?1049h\x1b[3J\x1b[2J\x1b[H");
    let _ = stdout.flush();
}
