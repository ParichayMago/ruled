mod csv;
mod formula;
mod render;
mod sheet;

use std::io::{self, Read, Write};
use std::process::ExitCode;

const USAGE: &str = "\
ruled: a spreadsheet that lives in a plain text file

Usage: ruled FILE.csv     work out the sheet and print it as a grid
       ruled -            read the sheet from standard input

The file is comma-separated text. Each cell holds a number (38.50), words
(Seed potatoes) or a formula starting with = (=D2+E2, =SUM(D2:D9)).
Put double quotes around a cell that contains a comma: \"Compost, 2 tonnes\".
Quotes also make a number into a label: \"3\" lines up with 3A, not with 25.

Formulas can use + - * / ^, brackets, cell references like D2, ranges like
D2:D9, and the functions SUM, AVERAGE, MIN, MAX, COUNT, ROUND and ABS.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = match args.as_slice() {
        [flag] if flag == "-h" || flag == "--help" => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        [path] => path,
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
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
    let _ = io::stdout().write_all(render::grid(&values).as_bytes());
    for problem in render::problems(&values) {
        eprintln!("{problem}");
    }
    ExitCode::SUCCESS
}
