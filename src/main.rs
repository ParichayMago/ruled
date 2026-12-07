mod csv;
mod formula;
mod render;
mod sheet;

use std::io::{self, Read, Write};
use std::process::ExitCode;

const USAGE: &str = "\
ruled: a spreadsheet that lives in a plain text file

Usage: ruled [--width N] FILE.csv   work out the sheet and print it as a grid
       ruled [--width N] -          read the sheet from standard input

In a terminal the grid fits the window: long words are shortened with …,
and if that isn't enough the columns are printed in parts, one under
another. --width N fits it to N characters instead; --width 0 never
shortens anything. Output to a file or pipe is not shortened unless
--width is given.

The file is comma-separated text. Each cell holds a number (38.50), words
(Seed potatoes) or a formula starting with = (=D2+E2, =SUM(D2:D9)).
Put double quotes around a cell that contains a comma: \"Compost, 2 tonnes\".
Quotes also make a number into a label: \"3\" lines up with 3A, not with 25.

Formulas can use + - * / ^, brackets, cell references like D2, ranges like
D2:D9, and the functions SUM, AVERAGE, MIN, MAX, COUNT, ROUND and ABS.
";

struct Options {
    path: String,
    /// `Some(0)` means no limit.
    width: Option<usize>,
}

enum Parsed {
    Run(Options),
    Help,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Parsed, String> {
    let mut args = args.into_iter();
    let mut path = None;
    let mut width = None;
    while let Some(arg) = args.next() {
        let width_value = match arg.as_str() {
            "-h" | "--help" => return Ok(Parsed::Help),
            "--width" => Some(args.next().ok_or("--width needs a number")?),
            _ => arg.strip_prefix("--width=").map(String::from),
        };
        if let Some(value) = width_value {
            let n = value
                .parse()
                .map_err(|_| format!("--width needs a number, not '{value}'"))?;
            width = Some(n);
        } else if arg.starts_with('-') && arg != "-" {
            return Err(format!("unknown option {arg}"));
        } else if path.replace(arg).is_some() {
            return Err("give just one sheet".into());
        }
    }
    let path = path.ok_or("which sheet? give a file name, or - for standard input")?;
    Ok(Parsed::Run(Options { path, width }))
}

/// The width of the terminal standard output goes to, if it is one.
fn terminal_width() -> Option<usize> {
    use std::io::IsTerminal;
    if !io::stdout().is_terminal() {
        return None;
    }
    window_columns().or_else(|| std::env::var("COLUMNS").ok()?.parse().ok())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn window_columns() -> Option<usize> {
    use std::ffi::{c_int, c_ulong};

    #[repr(C)]
    #[derive(Default)]
    struct WinSize {
        rows: u16,
        cols: u16,
        x_pixels: u16,
        y_pixels: u16,
    }
    extern "C" {
        fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    }
    #[cfg(target_os = "linux")]
    const TIOCGWINSZ: c_ulong = 0x5413;
    #[cfg(target_os = "macos")]
    const TIOCGWINSZ: c_ulong = 0x4008_7468;

    let mut size = WinSize::default();
    // SAFETY: TIOCGWINSZ only writes a `struct winsize` through the pointer.
    let ok = unsafe { ioctl(1, TIOCGWINSZ, &mut size as *mut WinSize) } == 0;
    (ok && size.cols > 0).then_some(size.cols as usize)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn window_columns() -> Option<usize> {
    None
}

fn main() -> ExitCode {
    let options = match parse_args(std::env::args().skip(1)) {
        Ok(Parsed::Run(options)) => options,
        Ok(Parsed::Help) => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("ruled: {message}\n");
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let path = &options.path;
    let max_width = match options.width {
        Some(0) => None,
        Some(n) => Some(n),
        None => terminal_width(),
    };

    let text = if path == "-" {
        let mut text = String::new();
        io::stdin().read_to_string(&mut text).map(|_| text)
    } else {
        std::fs::read_to_string(path)
    };
    let text = match text {
        Ok(text) => text,
        Err(e) => {
            eprintln!("ruled: can't read {path}: {e}");
            return ExitCode::FAILURE;
        }
    };

    let values = sheet::Sheet::from_csv(&text).evaluate();
    // Ignore write errors such as a closed pipe (`ruled accounts.csv | head`).
    let _ = io::stdout().write_all(render::grid(&values, max_width).as_bytes());
    for problem in render::problems(&values) {
        eprintln!("{problem}");
    }
    ExitCode::SUCCESS
}
