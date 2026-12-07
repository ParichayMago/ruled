use std::io::Write;
use std::process::{Command, Stdio};

fn ruled(args: &[&str], stdin: &str) -> (String, String, i32) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ruled"))
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
        out.status.code().unwrap(),
    )
}

#[test]
fn prints_the_example_accounts() {
    let (out, err, code) = ruled(&["examples/allotment.csv"], "");
    assert_eq!(code, 0);
    assert_eq!(err, "");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines[0],
        "   │ A             │ B                 │ C         │ D      │ E        │ F"
    );
    assert_eq!(
        lines[6],
        " 5 │ 2026-04-20    │ Plant sale        │ Events    │ 115.75 │          │  255.07"
    );
    assert_eq!(
        lines[10],
        " 9 │ Totals        │                   │           │ 355.75 │   203.67 │  152.08"
    );
}

#[test]
fn reads_standard_input_and_explains_errors() {
    let (out, err, code) = ruled(&["-"], "Seeds,10\n=A1+B1,=SUM(B1,5)\n");
    assert_eq!(code, 0);
    assert!(out.contains("2 │ #VALUE! │ 15"), "{out}");
    assert_eq!(err, "A2: #VALUE! 'Seeds' is text, not a number\n");
}

const RENT_ROLL: &str = "Plot,Tenant,Address,Notes,Due,Paid
\"1\",Alexandra Featherstonehaugh,14 Orchard Close,Paid by standing order,25,25
2A,J. Okafor,3 The Rise,,12.5,10
";

fn widest_line(s: &str) -> usize {
    s.lines().map(|l| l.chars().count()).max().unwrap_or(0)
}

#[test]
fn piped_output_is_full_width() {
    let (out, _, _) = ruled(&["-"], RENT_ROLL);
    assert!(widest_line(&out) > 80);
    assert!(!out.contains('…'));
    let (zero, _, _) = ruled(&["--width", "0", "-"], RENT_ROLL);
    assert_eq!(zero, out);
}

#[test]
fn width_option_fits_the_grid() {
    for args in [
        ["--width", "80", "-"].as_slice(),
        ["-", "--width=80"].as_slice(),
    ] {
        let (out, err, code) = ruled(args, RENT_ROLL);
        assert_eq!((code, err.as_str()), (0, ""));
        assert!(widest_line(&out) <= 80, "{out}");
        assert_eq!(out.lines().count(), 5, "one line per row: {out}");
        assert!(out.contains(" 12.5 │   10"), "{out}");
    }
}

#[test]
fn bad_width() {
    let (_, err, code) = ruled(&["--width", "wide", "-"], "");
    assert_eq!(code, 2);
    assert!(
        err.starts_with("ruled: --width needs a number, not 'wide'"),
        "{err}"
    );
    let (_, err, code) = ruled(&["-", "--width"], "");
    assert_eq!(code, 2);
    assert!(err.starts_with("ruled: --width needs a number"), "{err}");
}

#[test]
fn missing_file() {
    let (out, err, code) = ruled(&["no-such-file.csv"], "");
    assert_eq!(code, 1);
    assert_eq!(out, "");
    assert!(
        err.starts_with("ruled: can't read no-such-file.csv"),
        "{err}"
    );
}

#[test]
fn usage() {
    let (out, _, code) = ruled(&["--help"], "");
    assert_eq!(code, 0);
    assert!(out.contains("Usage: ruled [--width N] FILE.csv"));
    let (_, err, code) = ruled(&[], "");
    assert_eq!(code, 2);
    assert!(err.contains("Usage"));
}
