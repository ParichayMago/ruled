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
    // ruled may stop before reading, such as when an argument is wrong.
    let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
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

#[test]
fn rents_in_pounds_add_up_as_money() {
    let sheet = "Plot,Rent,Paid,Due\n1,£42.00,£21.00,=B2-C2\n2,£21.00,£21.00,=B3-C3\n\
                 Total,=SUM(B2:B3),=SUM(C2:C3),=SUM(D2:D3)\n";
    let (out, err, code) = ruled(&["-"], sheet);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(
        out.contains("2 │     1 │ £42.00 │ £21.00 │ £21.00"),
        "{out}"
    );
    assert!(
        out.contains("4 │ Total │ £63.00 │ £42.00 │ £21.00"),
        "{out}"
    );
    let (out, _, code) = ruled(&["check", "-"], sheet);
    assert_eq!(code, 0, "{out}");
}

#[test]
fn budget_shares_and_rates_show_as_percentages() {
    let sheet =
        "Line,Quarter,Share\nRent,£168.00,=B2/B$5\nSeeds,£30.50,=B3/B$5\nTools,£38.20,=B4/B$5\n\
                 Total,=SUM(B2:B4),=SUM(C2:C4)\nVAT,20%,=B5*B6\n";
    let (out, err, code) = ruled(&["-"], sheet);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    for line in [
        "2 │ Rent  │ £168.00 │  71%",
        "3 │ Seeds │  £30.50 │  12.9%",
        "5 │ Total │ £236.70 │ 100%",
        "6 │ VAT   │   20%   │ £47.34",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }
}

#[test]
fn days_late_and_reminder_dates() {
    let sheet = "Tenant,Due,Paid,Days late,Reminder\n\
                 A. Okafor,2026-10-01,2026-10-08,=C2-B2,=B2+28\n\
                 J. Singh,2026-10-01,2026-09-29,=C3-B3,=B3+28\n\
                 M. Byrne,2026-10-01,,=C4-B4,=B4+28\n\
                 Latest,,=MAX(C2:C4),=MAX(D2:D4)\n";
    let (out, err, code) = ruled(&["-"], sheet);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    for line in [
        "2 │ A. Okafor │ 2026-10-01 │ 2026-10-08 │         7 │ 2026-10-29",
        "3 │ J. Singh  │ 2026-10-01 │ 2026-09-29 │        -2 │ 2026-10-29",
        "4 │ M. Byrne  │ 2026-10-01 │            │           │ 2026-10-29",
        "5 │ Latest    │            │ 2026-10-08 │         7",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }
    let (out, _, code) = ruled(&["check", "-"], sheet);
    assert_eq!(code, 0, "{out}");
}

#[test]
fn status_column_from_if() {
    let sheet = "Tenant,Due,Paid,Owing,Status,Late?\n\
                 A. Okafor,£42.00,£21.00,=B2-C2,=IF(D2>0,\"owes\",\"paid\"),=D2>0\n\
                 J. Singh,£21.00,£21.00,=B3-C3,\"=IF(D3>0,\"\"owes\"\",\"\"paid\"\")\",=D3>0\n";
    let (out, err, code) = ruled(&["-"], sheet);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert!(
        out.contains("2 │ A. Okafor │ £42.00 │ £21.00 │ £21.00 │ owes   │ TRUE"),
        "{out}"
    );
    assert!(
        out.contains("3 │ J. Singh  │ £21.00 │ £21.00 │  £0.00 │ paid   │ FALSE"),
        "{out}"
    );
}

#[test]
fn agm_report_by_plot_size() {
    let sheet = "Plot,Tenant,Size,Rent,Paid,Due,Paid on,Notes,Owing\n\
                 1,A. Okafor,full,£42.00,£42.00,2026-10-01,2026-09-28,,=D2-E2\n\
                 2A,J. Singh,half,£21.00,£10.50,2026-10-01,2026-10-03,,=D3-E3\n\
                 2B,M. Byrne,half,£21.00,,2026-10-01,,,=D4-E4\n\
                 \n\n\n\n\n\n\n\n\n\
                 Full plots,=SUMIF(C2:C13,\"full\",D2:D13)\n\
                 Half plots,=SUMIF(C2:C13,\"half\",D2:D13)\n\
                 Still owe,=COUNTIF(I2:I13,\">0\")\n";
    let (out, err, code) = ruled(&["-"], sheet);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    for line in [
        "14 │ Full plots │    £42.00 │",
        "15 │ Half plots │    £42.00 │",
        "16 │ Still owe  │      2    │",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }
    let (out, _, code) = ruled(&["check", "-"], sheet);
    assert_eq!(code, 0, "{out}");
}

const OVERDUE: &str = "Tenant,Due,Paid,Days late\n\
    A. Okafor,2026-10-01,2026-10-08,=IF(C2=\"\",TODAY()-B2,C2-B2)\n\
    M. Byrne,2026-10-01,,=IF(C3=\"\",TODAY()-B3,C3-B3)\n\
    Today,=TODAY()\n";

#[test]
fn days_overdue_up_to_a_chosen_today() {
    for args in [
        ["--today", "2026-10-15", "-"].as_slice(),
        ["-", "--today=2026-10-15"].as_slice(),
    ] {
        let (out, err, code) = ruled(args, OVERDUE);
        assert_eq!((code, err.as_str()), (0, ""), "{out}");
        assert!(
            out.contains("2 │ A. Okafor │ 2026-10-01 │ 2026-10-08 │         7"),
            "{out}"
        );
        assert!(
            out.contains("3 │ M. Byrne  │ 2026-10-01 │            │        14"),
            "{out}"
        );
        assert!(out.contains("4 │ Today     │ 2026-10-15"), "{out}");
    }
    for (args, message) in [
        (
            ["--today", "15/10/2026", "-"].as_slice(),
            "ruled: --today needs a date such as 2026-10-15, not '15/10/2026'",
        ),
        (
            ["-", "--today"].as_slice(),
            "ruled: --today needs a date such as 2026-10-15\n",
        ),
    ] {
        let (_, err, code) = ruled(args, "");
        assert_eq!(code, 2);
        assert!(err.starts_with(message), "{err}");
    }
}

/// The date TODAY() gives with the time zone set to `tz`.
fn today_in(tz: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_ruled"))
        .args(["-"])
        .env("TZ", tz)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            child.stdin.take().unwrap().write_all(b"=TODAY()\n")?;
            child.wait_with_output()
        })
        .unwrap();
    let out = String::from_utf8(out.stdout).unwrap();
    out.lines()
        .last()
        .unwrap()
        .rsplit(' ')
        .next()
        .unwrap()
        .to_string()
}

#[test]
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn today_is_the_local_date() {
    // Fourteen hours ahead of Greenwich and twelve behind are always on
    // different dates, with Greenwich's date in between.
    let (ahead, utc, behind) = (
        today_in("AHEAD-14"),
        today_in("UTC0"),
        today_in("BEHIND+12"),
    );
    assert!(ahead > behind, "{ahead} {behind}");
    assert!(behind <= utc && utc <= ahead, "{behind} {utc} {ahead}");
    assert_eq!(utc.len(), "2026-10-15".len(), "{utc}");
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

/// Runs ruled in a fresh folder holding `files`.
fn ruled_in(dir_name: &str, files: &[(&str, &str)], args: &[&str]) -> (String, String, i32) {
    let dir = std::env::temp_dir().join(format!("ruled-test-{}-{dir_name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_ruled"))
        .args(args)
        .current_dir(&dir)
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    (
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
        out.status.code().unwrap(),
    )
}

const GOOD: &str = "Due,Paid\n25,20\n=SUM(A2:A2),=SUM(B2:B2)\n";
const BROKEN: &str =
    "Due,Paid,Owing\n25,20,=A2-B2\n=SUM(A2:A2,=SUM(B2:B2),=SUMM(C2:C2)\n,,=A3-B3\n";

#[test]
fn check_lists_broken_cells_for_each_sheet_and_fails() {
    let files = [
        ("rents.csv", BROKEN),
        ("budget.csv", GOOD),
        ("plots.csv", "=1/0\n"),
    ];
    let (out, err, code) = ruled_in(
        "broken",
        &files,
        &["check", "rents.csv", "budget.csv", "plots.csv"],
    );
    assert_eq!(err, "");
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "rents.csv: A3: #ERROR! can't read =SUM(A2:A2: missing ')' after function arguments\n\
         rents.csv: C3: #NAME? there is no function called SUMM\n\
         plots.csv: A1: #DIV/0! division by zero\n\
         Checked 3 sheets: 3 broken cells in 2 sheets.\n"
    );
}

#[test]
fn both_commands_point_to_the_line_with_a_missing_quote() {
    let cash = "Item,Spend\nFees,240\n\"Seed order, Kings,38.5\nWater,62.18\n\"Compost, 2 tonnes\",90\nTotal,=SUM(B2:B5)\n";
    let message =
        "A3: #QUOTE! the quote before 'Seed order, Kings,38…' on line 3 has no closing quote";

    let (out, err, code) = ruled(&["-"], cash);
    assert_eq!(code, 0);
    assert_eq!(err, format!("{message}\n"));
    assert!(out.contains("5 │ Compost, 2 tonnes │   90"), "{out}");
    assert!(out.contains("6 │ Total             │ #QUOTE!"), "{out}");

    let (out, _, code) = ruled_in("quote", &[("cash.csv", cash)], &["check"]);
    assert_eq!(code, 1);
    assert_eq!(
        out,
        format!("cash.csv: {message}\nChecked 1 sheet: 1 broken cell in 1 sheet.\n")
    );
}

#[test]
fn check_passes_clean_sheets() {
    let files = [("budget.csv", GOOD), ("rents.csv", GOOD)];
    let (out, _, code) = ruled_in("clean", &files, &["check", "budget.csv", "rents.csv"]);
    assert_eq!(
        (code, out.as_str()),
        (0, "Checked 2 sheets: no broken cells.\n")
    );
}

#[test]
fn check_with_no_names_checks_every_csv_here() {
    let files = [
        ("rents.csv", BROKEN),
        ("budget.CSV", GOOD),
        ("notes.txt", "=1/0\n"),
        ("a.csv", "=1/0\n"),
    ];
    let (out, _, code) = ruled_in("all", &files, &["check"]);
    assert_eq!(code, 1);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "a.csv: A1: #DIV/0! division by zero");
    assert!(lines[1].starts_with("rents.csv: A3: "), "{out}");
    assert_eq!(lines[3], "Checked 3 sheets: 3 broken cells in 2 sheets.");

    let (_, err, code) = ruled_in("none", &[("notes.txt", "")], &["check"]);
    assert_eq!(code, 2);
    assert!(err.contains("no .csv files"), "{err}");
}

#[test]
fn check_fails_when_a_sheet_cannot_be_read() {
    let (out, _, code) = ruled_in(
        "missing",
        &[("a.csv", GOOD)],
        &["check", "a.csv", "gone.csv"],
    );
    assert_eq!(code, 1);
    assert!(out.starts_with("gone.csv: can't read it: "), "{out}");
    assert!(
        out.ends_with("Checked 2 sheets: no broken cells. 1 sheet couldn't be read.\n"),
        "{out}"
    );
}

#[test]
fn showing_two_sheets_points_to_check() {
    let (_, err, code) = ruled(&["a.csv", "b.csv"], "");
    assert_eq!(code, 2);
    assert!(err.contains("ruled check"), "{err}");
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
    assert!(out.contains("Usage: ruled [--width N] [--today DATE] FILE.csv"));
    let (_, err, code) = ruled(&[], "");
    assert_eq!(code, 2);
    assert!(err.contains("Usage"));
}

const RENTS: &str = "Plot,Rent,Paid,Due\n\
                     \"1\",£42.00,£42.00,=B2-C2\n\
                     \"2\",£42.00,£20.00,=B3-C3\n\
                     \"3\",£42.00,£42.00,=B4-C4\n\
                     \"4\",£21.00,,=B5-C5\n\
                     Total,=SUM(B2:B5),=SUM(C2:C5),=SUM(D2:D5)\n";

#[test]
fn insert_adds_a_row_to_the_file_and_formulas_follow() {
    let dir = std::env::temp_dir().join(format!("ruled-test-{}-insert", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("rents.csv");
    std::fs::write(&path, RENTS).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ruled"))
        .args(["insert", path.to_str().unwrap(), "5"])
        .output()
        .unwrap();
    let after = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!(
            "Added a blank row 5 to {}; 4 formulas changed to follow.\n",
            path.display()
        )
    );
    assert_eq!(
        after,
        "Plot,Rent,Paid,Due\n\
         \"1\",£42.00,£42.00,=B2-C2\n\
         \"2\",£42.00,£20.00,=B3-C3\n\
         \"3\",£42.00,£42.00,=B4-C4\n\
         \n\
         \"4\",£21.00,,=B6-C6\n\
         Total,=SUM(B2:B6),=SUM(C2:C6),=SUM(D2:D6)\n"
    );
}

#[test]
fn insert_from_standard_input_points_out_totals_that_miss_the_row() {
    let (out, err, code) = ruled(&["insert", "-", "6"], RENTS);
    assert_eq!(code, 0, "{err}");
    assert!(out.ends_with("=B5-C5\n\nTotal,=SUM(B2:B5),=SUM(C2:C5),=SUM(D2:D5)\n"));
    assert_eq!(
        err,
        "Added a blank row 6 to the sheet; 0 formulas changed to follow.\n\
         Worth a look:\n  \
         B7: =SUM(B2:B5) stops just above the new row 6, so it doesn't include it\n  \
         C7: =SUM(C2:C5) stops just above the new row 6, so it doesn't include it\n  \
         D7: =SUM(D2:D5) stops just above the new row 6, so it doesn't include it\n"
    );
}

#[test]
fn insert_needs_a_sheet_and_a_row_in_it() {
    let (_, err, code) = ruled(&["insert", "-"], "");
    assert_eq!(code, 2);
    assert!(
        err.starts_with("ruled: insert needs a sheet and a row number"),
        "{err}"
    );
    let (_, err, code) = ruled(&["insert", "-", "0"], "");
    assert_eq!(code, 2);
    assert!(
        err.starts_with(
            "ruled: the row or column to insert must be a row number from 1 or a column letter"
        ),
        "{err}"
    );
    let (out, err, code) = ruled(&["insert", "-", "9"], RENTS);
    assert_eq!((code, out.as_str()), (1, ""));
    assert_eq!(
        err,
        "ruled: can't insert a row in the sheet: row 9 is past the end of the sheet, \
         which has 6 rows; the new row can be 1 to 7\n"
    );
}

#[test]
fn fill_copies_formulas_into_the_file_from_the_cells_above() {
    let dir = std::env::temp_dir().join(format!("ruled-test-{}-fill", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("rents.csv");
    let sheet = RENTS.replace("\"4\",£21.00,,=B5-C5", "\"4\",£21.00,,");
    std::fs::write(&path, sheet).unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_ruled"))
            .args(args)
            .output()
            .unwrap();
        (
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
            out.status.code().unwrap(),
        )
    };
    let path_str = path.to_str().unwrap();
    let (out, err, code) = run(&["fill", path_str, "D5"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(
        out,
        format!("Filled 1 cell in {path_str} from the formulas above them.\n")
    );
    let (out, _, code) = run(&["fill", path_str, "D3:D5"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("Filled 3 cells in "), "{out}");
    let (_, err, code) = run(&["fill", path_str, "C5"]);
    assert_eq!(code, 1);
    assert_eq!(
        err,
        format!("ruled: can't fill {path_str}: there's no formula in C4 to copy into C5\n")
    );
    let after = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(after, RENTS);
}

#[test]
fn fill_from_standard_input_says_what_it_replaced() {
    let sheet = "Due\n=A1\n=A1\n=A1\n";
    let (out, err, code) = ruled(&["fill", "-", "A3:A4"], sheet);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "Due\n=A1\n=A2\n=A3\n");
    assert_eq!(
        err,
        "Filled 2 cells in the sheet from the formulas above them, \
         replacing 2 formulas that were there.\n"
    );
    let (_, err, code) = ruled(&["fill", "-", "A3:"], sheet);
    assert_eq!(code, 2);
    assert!(err.starts_with("ruled: 'A3:' isn't a cell"), "{err}");
    let (_, err, code) = ruled(&["fill", "-"], sheet);
    assert_eq!(code, 2);
    assert!(
        err.starts_with("ruled: fill needs a sheet and the cells"),
        "{err}"
    );
}

#[test]
fn delete_takes_a_row_out_of_the_file_and_closes_up_the_formulas() {
    let dir = std::env::temp_dir().join(format!("ruled-test-{}-delete", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("rents.csv");
    let path_str = path.to_str().unwrap().to_string();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_ruled"))
            .args(args)
            .output()
            .unwrap();
        (
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
            out.status.code().unwrap(),
            std::fs::read_to_string(&path).unwrap(),
        )
    };

    // Row 5 is used by the cell under the totals, so nothing changes.
    let used = format!("{RENTS}Last,=D5\n");
    std::fs::write(&path, &used).unwrap();
    let (out, err, code, after) = run(&["delete", &path_str, "5"]);
    assert_eq!((code, out.as_str(), after.as_str()), (1, "", used.as_str()));
    assert_eq!(
        err,
        format!(
            "ruled: can't take out row 5 of {path_str}: 1 cell uses it:\n  \
             B7: =D5 uses D5\n\
             Change that formula so it doesn't use row 5, then take the row out.\n"
        )
    );

    std::fs::write(&path, RENTS).unwrap();
    let (out, err, code, after) = run(&["delete", &path_str, "4"]);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(
        out,
        format!(
            "Took out row 4 of {path_str}; 4 formulas changed to follow. It held:\n  \
             \"3\",£42.00,£42.00,=B4-C4\n"
        )
    );
    assert_eq!(
        after,
        "Plot,Rent,Paid,Due\n\
         \"1\",£42.00,£42.00,=B2-C2\n\
         \"2\",£42.00,£20.00,=B3-C3\n\
         \"4\",£21.00,,=B4-C4\n\
         Total,=SUM(B2:B4),=SUM(C2:C4),=SUM(D2:D4)\n"
    );
}

#[test]
fn delete_from_standard_input_and_bad_rows() {
    let (out, err, code) = ruled(&["delete", "-", "1"], "Due\n5\n=A2\n");
    assert_eq!((code, out.as_str()), (0, "5\n=A1\n"));
    assert_eq!(
        err,
        "Took out row 1 of the sheet; 1 formula changed to follow. It held:\n  Due\n"
    );
    let (_, err, code) = ruled(&["delete", "-", "5x"], "");
    assert_eq!(code, 2);
    assert!(
        err.starts_with(
            "ruled: the row or column to take out must be a row number from 1 or a column \
             letter such as E, not '5x'"
        ),
        "{err}"
    );
    let (_, err, code) = ruled(&["delete", "-", "4"], "a\nb\n");
    assert_eq!(code, 1);
    assert_eq!(
        err,
        "ruled: can't take out row 4 of the sheet: there's no row 4; the sheet has 2 rows\n"
    );
}

#[test]
fn delete_says_which_balances_carry_on_from_the_row_above() {
    let doubled = "Item,Spent,Balance\nStart,,100\nPadlocks,12.99,=C2-B3\n\
                   Padlocks,12.99,=C3-B4\nWater,30,=C4-B5\n";
    let (out, err, code) = ruled(&["delete", "-", "4"], doubled);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        out,
        "Item,Spent,Balance\nStart,,100\nPadlocks,12.99,=C2-B3\nWater,30,=C3-B4\n"
    );
    assert_eq!(
        err,
        "Took out row 4 of the sheet; 1 formula changed to follow. It held:\n  \
         Padlocks,12.99,=C3-B4\n\
         Carried on from the row above the one taken out:\n  C4: =C3-B4\n"
    );
}

#[test]
fn insert_and_delete_take_a_column_letter() {
    let roll = "Plot,Deposit,Due\n\"1\",£20.00,=B2*2\nTotal,=SUM(B2:B2),=SUM(C2:C2)\n";
    let (out, err, code) = ruled(&["insert", "-", "C"], roll);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        out,
        "Plot,Deposit,,Due\n\"1\",£20.00,,=B2*2\nTotal,=SUM(B2:B2),,=SUM(D2:D2)\n"
    );
    assert_eq!(
        err,
        "Added a blank column C to the sheet; 1 formula changed to follow.\n\
         Worth a look:\n  D2: =B2*2 still uses B2, to the left of the new column C\n"
    );
    let (out, err, code) = ruled(&["delete", "-", "c"], &out);
    assert_eq!((code, out.as_str()), (0, roll), "{err}");
    assert_eq!(
        err,
        "Took out column C of the sheet; 1 formula changed to follow. It held:\n  \
         no filled cells\n"
    );
    let (out, err, code) = ruled(&["delete", "-", "B"], roll);
    assert_eq!((code, out.as_str()), (1, ""));
    assert_eq!(
        err,
        "ruled: can't take out column B of the sheet: 1 cell uses it:\n  \
         C2: =B2*2 uses B2\n\
         Change that formula so it doesn't use column B, then take the column out.\n"
    );
}

#[test]
fn fill_right_copies_from_the_cell_on_the_left() {
    let budget = "Line,Jan,Feb\nIncome,400,420\nOut,150,160\nLeft over,=B2-B3,\n";
    let (_, err, code) = ruled(&["fill", "-", "C4"], budget);
    assert_eq!(code, 1);
    assert_eq!(
        err,
        "ruled: can't fill the sheet: there's no formula in C3 to copy into C4; \
         to copy B4 from the left, add --right\n"
    );
    let filled = "Line,Jan,Feb\nIncome,400,420\nOut,150,160\nLeft over,=B2-B3,=C2-C3\n";
    for args in [
        ["fill", "--right", "-", "C4"],
        ["fill", "-", "C4", "--right"],
    ] {
        let (out, err, code) = ruled(&args, budget);
        assert_eq!((code, out.as_str()), (0, filled), "{err}");
        assert_eq!(
            err,
            "Filled 1 cell in the sheet from the formulas to their left.\n"
        );
    }
    let (out, _, code) = ruled(&["fill", "-", "C"], budget);
    assert_eq!((code, out.as_str()), (0, filled));
    let (_, err, code) = ruled(&["insert", "--right", "-", "C"], budget);
    assert_eq!(code, 2);
    assert!(err.starts_with("ruled: unknown option --right"), "{err}");
}

#[test]
fn set_puts_a_payment_in_and_shows_its_row_worked_out() {
    let dir = std::env::temp_dir().join(format!("ruled-test-{}-set", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("rents.csv");
    std::fs::write(&path, RENTS).unwrap();
    let path_str = path.to_str().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ruled"))
        .args(["set", path_str, "C3", "£30.00"])
        .output()
        .unwrap();
    let after = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8(out.stderr).unwrap(), "");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!(
            "Set C3 in {path_str} to £30.00 (it was £20.00).\n\
             \x20 │ A    │ B      │ C      │ D\n\
             ──┼──────┼────────┼────────┼───────\n\
             1 │ Plot │ Rent   │ Paid   │ Due\n\
             3 │ 2    │ £42.00 │ £30.00 │ £12.00\n\
             Also changed:\n  \
             C6: £104.00 → £114.00\n  \
             D6: £43.00 → £33.00\n"
        )
    );
    assert_eq!(after, RENTS.replace("£42.00,£20.00", "£42.00,£30.00"));
}

#[test]
fn set_from_standard_input_and_what_it_refuses() {
    let sheet = "Item,Spent\nSeeds,\nTotal,=SUM(B2:B2)\n";
    let (out, err, code) = ruled(&["set", "-", "B2", "-£5.50"], sheet);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "Item,Spent\nSeeds,-£5.50\nTotal,=SUM(B2:B2)\n");
    assert!(
        err.starts_with("Set B2 in the sheet to -£5.50 (it was blank).\n"),
        "{err}"
    );
    assert!(
        err.ends_with("Also changed:\n  B3: 0 → -£5.50\n"),
        "{err}"
    );
    // Words are put together, and quoted if they need it.
    let (out, _, code) = ruled(&["set", "-", "A2", "Seeds,", "late"], sheet);
    assert_eq!(
        (code, out.as_str()),
        (0, "Item,Spent\n\"Seeds, late\",\nTotal,=SUM(B2:B2)\n")
    );
    let (out, err, code) = ruled(&["set", "-", "B3", "=SUM(B2:"], sheet);
    assert_eq!((code, out.as_str()), (1, ""));
    assert_eq!(
        err,
        "ruled: can't set B3 in the sheet: =SUM(B2: can't be read: range B2: needs a cell after ':'\n"
    );
    let (out, err, code) = ruled(&["set", "-", "A1", "Item"], sheet);
    assert_eq!((code, out.as_str()), (0, sheet));
    assert_eq!(
        err,
        "A1 in the sheet already holds Item; nothing changed.\n"
    );
    let (_, err, code) = ruled(&["set", "-", "B2"], sheet);
    assert_eq!(code, 2);
    assert!(
        err.starts_with("ruled: set needs a sheet, a cell and what to put in it"),
        "{err}"
    );
    let (_, err, code) = ruled(&["set", "-", "B", "1"], sheet);
    assert_eq!(code, 2);
    assert!(
        err.starts_with("ruled: 'B' isn't a cell such as H13"),
        "{err}"
    );
}
