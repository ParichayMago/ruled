Ruled: a spreadsheet that lives in plain text files.

A sheet is an ordinary comma-separated (`.csv`) file, so it diffs cleanly in
git and opens in any text editor or spreadsheet program. `ruled` works out
the formulas and prints the result as a lined-up grid.

```
$ ruled examples/allotment.csv
   │ A             │ B                 │ C         │ D      │ E        │ F
───┼───────────────┼───────────────────┼───────────┼────────┼──────────┼────────
 1 │ Date          │ Item              │ Category  │ Income │ Spending │ Balance
 2 │ 2026-01-10    │ Membership fees   │ Subs      │ 240    │          │  240
 3 │ 2026-02-03    │ Seed potatoes     │ Supplies  │        │    38.5  │  201.5
 ...
```

## Fitting the window

In a terminal, the grid is fitted to the window so rows don't wrap. Long
words are shortened with `…` first (never below 10 characters, and numbers
are never shortened). If the sheet is still too wide, its columns are
printed in parts, one under another; each part repeats the row numbers and
column A, so you can tell which row is which. Long labels in column A are
shortened in that case, so it takes up no more than about a third of the
window.

- `ruled --width 100 sheet.csv` fits the grid to 100 characters instead.
- `ruled --width 0 sheet.csv` never shortens anything.
- Output sent to a file or another program is full width unless you give
  `--width`, so `ruled sheet.csv | less -S` shows everything with sideways
  scrolling.

## Checking sheets before a commit

`ruled check` works out sheets without printing them and lists every cell
whose formula went wrong, one per line:

```
$ ruled check rents.csv budget.csv plots.csv
rents.csv: C4: #ERROR! can't read =SUM(C2:C13: missing ')' after function arguments
plots.csv: F9: #NAME? there is no function called SUMM
Checked 3 sheets: 2 broken cells in 2 sheets.
```

With no file names it checks every `.csv` file in the current folder. It
exits with status 1 if any cell is broken or a sheet can't be read, and 0
otherwise. Only the cell where a mistake is gets listed, not the cells that
use it.

To run it before every commit, save this as `.git/hooks/pre-commit` in the
folder with your sheets and make it executable (`chmod +x
.git/hooks/pre-commit`):

```sh
#!/bin/sh
# Stop the commit if any sheet has a broken cell.
exec ruled check
```

The hook runs in the top folder of the repository and checks the sheets as
they are on disk. If `ruled` isn't on your `PATH`, write its full path
instead. `git commit --no-verify` skips the hook when you need to.

## Setting a cell

`ruled set` puts something in one cell without opening the file, so you
don't count commas along the row to find it. To record Ben's payment in
the Paid column:

```
$ ruled set rents.csv H3 £53.50
Set H3 in rents.csv to £53.50 (it was blank).
  │ A    │ B      │ C    │ D      │ E       │ F           │ G      │ H      │ I      │ J
──┼──────┼────────┼──────┼────────┼─────────┼─────────────┼────────┼────────┼────────┼───────
1 │ Plot │ Tenant │ Size │ Rent   │ Deposit │ Key deposit │ Due    │ Paid   │ Owing  │ Status
3 │ 2    │ Ben    │ full │ £42.00 │  £20.00 │       £5.00 │ £67.00 │ £53.50 │ £13.50 │ owes
Also changed:
  H6: £103.00 → £156.50
  I6: £67.00 → £13.50
```

It says what the cell held before, shows the row worked out under the
headings in row 1, and lists the other cells whose values changed, such
as totals (the first five, and how many more). Only that cell changes in
the file.

Write the value as you would in the file: `£53.50`, `2026-10-01`,
`"3"` for a label, or a formula. Words with a comma are put in quotes for
you, and several words are put together, so `ruled set rents.csv B3 Ben
Smith` works. Put a formula in single quotes, as in `ruled set rents.csv
G3 '=D3+E3+F3'`, because brackets and some signs mean something to the
shell. A formula that can't be read is refused, and the file is left as it
was. `''` empties the cell. The row has to be in the sheet already (add it
with `ruled insert`), but the cell can be past the end of its row.

## Adding a row

`ruled insert` puts a blank row into a sheet's file and changes the
formulas to follow. If plot 3 on row 4 is split into 3A and 3B, this makes
row 5 the blank row for 3B:

```
$ ruled insert rents.csv 5
Added a blank row 5 to rents.csv; 14 formulas changed to follow.
```

The old row 5 and every row below it move down one, and every formula still
uses the same cells as before, wherever it is in the sheet: `=B5-C5` on the
old row 5 becomes `=B6-C6`, and `=IF(D9>0,…)` becomes `=IF(D10>0,…)`. A
range the new row lands inside grows to cover it, so the totals
`=SUM(C2:C9)` become `=SUM(C2:C10)`. `$` signs make no difference here.
Nothing else in the file changes: quotes, spaces and line endings stay as
they were written. The new row is blank: type in its figures, then give it
the formulas from the row above with `ruled fill rents.csv 5` (see below).

A range only grows when the new row is inside it. A row put in just above a
range's first row or just below its last row is outside it, so the command
points such totals out, along with a formula on the row below that still
uses the row above the new one, as a running balance does:

```
$ ruled insert rents.csv 10
Added a blank row 10 to rents.csv; 0 formulas changed to follow.
Worth a look:
  B12: =SUM(B2:B9) stops just above the new row 10, so it doesn't include it
  C12: =SUM(C2:C9) stops just above the new row 10, so it doesn't include it
  ...
```

To add a plot at the end of the list, either change such a total by hand or
put the row in above the last plot and move that plot's line down.

The row can be anywhere from 1 to one past the last row. With `-` for the
file, as in `ruled insert - 5`, it reads the sheet from standard input and
writes the new one to standard output.

## Copying formulas down or across

`ruled fill` copies a formula from the cell above, with its row numbers
moved down to the new row, so you don't type the same formula again:

```
$ ruled fill rents.csv F6
Filled 1 cell in rents.csv from the formulas above them.
```

If F5 is `=D5+E5`, F6 becomes `=D6+E6`. As in other spreadsheet programs, a
`$` before a row number keeps it, so a share of the total, `=B5/B$12`,
becomes `=B6/B$12`. You can say which cells to fill in three ways, and give
several at once:

- a cell, `F6`, filled from F5;
- a stretch of a column, `F6:F20`, filled from F5 down, or a block such as
  `F6:I20`, where each column is filled from its own cell above;
- a row number, `6`, which copies every formula in row 5 into row 6, the
  quickest way to finish a row added with `ruled insert`.

Only blank cells and cells with a formula are filled, so nothing you've
typed is written over: if a cell in the way holds a figure or words, or the
cell above it has no formula, it says so and leaves the file alone. A
formula in the way is replaced, and the message says how many were. As with
`insert`, nothing else in the file changes, and `ruled fill - 6` reads the
sheet from standard input and writes the new one to standard output.

To copy from the cell on the left instead, as for a new month in a budget
laid out by column, add `--right`. The column letters follow, so B8's
`=SUM(B3:B7)` becomes `=SUM(C3:C7)` in C8:

```
$ ruled fill budget.csv C8:C9 --right
Filled 2 cells in budget.csv from the formulas to their left.
```

A stretch or block is filled from the left in turn, so `D9:H9 --right`
copies C9 along the row, and a `$` keeps a column as it is. A column
letter on its own, as in `ruled fill budget.csv C`, copies every formula in
column B into column C, without needing `--right`; a row number is only
for copying down. If you fill a cell without `--right` and there's no
formula above it but there is one on its left, the message says so.

## Taking a row out

`ruled delete` takes a row out of a sheet's file and closes up the formulas
around the gap. If plot 6B on row 4 has been merged into 6A:

```
$ ruled delete rents.csv 4
Took out row 4 of rents.csv; 6 formulas changed to follow. It held:
  6B,Cat,£21.00,,=C4-D4,"=IF(E4>0,""owes"",""paid"")"
```

The rows below move up one, and every formula keeps using the same cells,
so `=C5-D5` on the old row 5 becomes `=C4-D4`. A range across the row
shrinks, so the totals `=SUM(C2:C5)` become `=SUM(C2:C4)`, including when
the row is the first or last in the range. It shows what the row held, so
you can check it was the right one; the rest of the file is kept as it was
written.

A running balance carries on from the row above the one taken out. If the
padlocks went into the cash book twice, on rows 7 and 8:

```
$ ruled delete cashbook.csv 8
Took out row 8 of cashbook.csv; 5 formulas changed to follow. It held:
  2026-06-14,Shed padlocks,Repairs,,12.99,=F7+D8-E8
Carried on from the row above the one taken out:
  F8: =F7+D8-E8
```

The next entry's balance was `=F8+D9-E9`, using the doubled entry's
balance in F8. It's now `=F7+D8-E8`, picking up from the first padlocks,
so every balance below is as if they had been entered once. This works for
any formula filled down a column, which is the formula above it moved down
a row (as `ruled fill` makes them): each reference it had to the row taken
out moves to the row above, keeping the same distance as the rest of the
column.

Any other cell that uses a cell in the row, or a range inside it, would
have nothing left to use. That includes a `$` row such as `F$8`, a formula
that isn't the one above it moved down, and the balance after the very
first entry, which has no balance above to carry on from. Then the command
lists those cells and changes nothing:

```
$ ruled delete rents.csv 4
ruled: can't take out row 4 of rents.csv: 1 cell uses it:
  C8: =C4 uses C4
Change that formula so it doesn't use row 4, then take the row out.
```

To take out the first entry of a cash book, first make the second entry's
balance start afresh, such as `=D3-E3` in place of `=F2+D3-E3`. A total
that only adds up a range across the row is never in the way, since it
just shrinks.

`ruled delete - 4` reads the sheet from standard input and writes the new
one to standard output.

## Adding or taking out a column

`ruled insert` and `ruled delete` take a column letter in place of a row
number and work the same way across. To put a Key deposit column between
Deposit in D and Due in E:

```
$ ruled insert rents.csv E
Added a blank column E to rents.csv; 12 formulas changed to follow.
Worth a look:
  F2:F5: =C2+D2, and the same down to F5, still use D2 and the cells below it, to the left of the new column E
```

Due and every column to its right move one column right, and every
formula keeps using the same cells: Owing, `=E2-F2`, becomes `=F2-G2`, and
the totals `=SUM(E2:E5)` become `=SUM(F2:F5)`. A range the new column lands
inside grows, so `=SUM(B2:F2)` becomes `=SUM(B2:G2)`. Each row gets an
empty cell in column E, apart from rows that end before it, which have no
cells to move. Type the heading and deposits in, then add the new column to
Due's formula, as the note above suggests: `ruled fill rents.csv F3:F5`
copies a changed `F2` down the column. For a sheet laid out by column, such
as a budget with a column for each month, `ruled fill budget.csv C` gives
a new month column C the formulas from column B.

`ruled delete rents.csv E` takes column E out, moving the columns to its
right one column left and shrinking ranges across it. It shows the
column's filled cells, so you can check it was the right one. As with
rows, if another cell uses a cell in the column it lists those cells and
changes nothing, and a formula filled across a row, such as a running
total by month, carries on from the column to the left. Formulas filled
down a column are listed together:

```
$ ruled delete rents.csv D
ruled: can't take out column D of rents.csv: 4 cells use it:
  E2:E5: =C2+D2, and the same down to E5, use D2 and the cells below
Change those formulas so they don't use column D, then take the column out.
```

Cells can't be moved along a row with a quote that doesn't close before
the column, because the cells after that quote are lost; fix it first
(`ruled check` shows it).

## Building

```
cargo build --release
```

The program is `target/release/ruled`, a single file with no other parts;
copy it wherever you like.

## Writing a sheet

Each line is a row and commas separate the cells. Row 1 is the first line,
columns are lettered A, B, C…, so the cell in column D of line 2 is `D2`.

- **Numbers**: `240`, `38.50`, `-12`, `1e3`.
- **Money**: `£42.00`, `£42`, `-£5.50`. Write thousands as `"£1,234.56"`, in
  quotes because of the comma. Money is shown in pounds and pence, `£42.00`.
- **Percentages**: `5%`, `2.25%`, `-10%`. A percentage stands for its
  fraction, so `5%` is 0.05 and `=B2*5%` is 5% of B2.
- **Dates**: year, month and day, `2026-10-01`. Other ways of writing a date,
  such as `01/10/2026`, are words.
- **Words**: anything else, such as `Seed potatoes`. Put double
  quotes around words that contain a comma: `"Compost, 2 tonnes"`.
- **Labels that look like numbers**: put them in double quotes. In a plot
  column with `"1"`, `2A`, `2B`, `"3"`, every plot is a label and lines up on
  the left. Quoted labels aren't counted by `SUM` and can't be used in
  arithmetic.
- **Formulas** start with `=`: `=D2+E2`, `=F2+D3-E3`, `=SUM(D2:D7)`.
  Commas inside a formula's brackets or its own quoted words don't need the
  cell to be quoted: `=ROUND(E9/6, 2)`, `=IF(D3>0,"owes","paid")`.

Formulas can use `+ - * / ^`, brackets, cell references, ranges such as
`D2:D7`, words in double quotes such as `"owes"`, the comparisons
`= <> < <= > >=`, and these functions:

| Function | Gives |
|---|---|
| `SUM(...)` | the total |
| `AVERAGE(...)` | the mean |
| `MIN(...)`, `MAX(...)` | the smallest or largest |
| `COUNT(...)` | how many numbers there are |
| `ROUND(x, places)` | `x` rounded half away from zero (`places` defaults to 0) |
| `ABS(x)` | `x` without its sign |
| `IF(test, if true, if false)` | one of the two, picked by a test such as `D3>0` |
| `COUNTIF(range, test)` | how many cells in the range pass the test |
| `TODAY()` | today's date |
| `SUMIF(range, test, range to add)` | the total of the cells to add whose partner in the first range passes |

`SUM`, `AVERAGE`, `MIN`, `MAX` and `COUNT` skip words and blank cells in a
range, so a range can include a heading. Elsewhere, a blank cell counts as 0.

A comparison on its own shows `TRUE` or `FALSE`, and `IF` uses it to pick
what to show: `=IF(D3>0,"owes","paid")`. Only the part it picks is worked
out, so `=IF(B2=0,0,A2/B2)` doesn't divide by zero, and with no `if false`
it shows a blank. Numbers, money and percentages compare by size, dates by
which is later, and words alphabetically, ignoring capitals, so
`=IF(E2="Paid",…)` matches `paid`. A blank cell is 0 next to a number and
equals `""`, so `=IF(C2="","not paid","paid")` works. Things of
different sorts, such as words and numbers, are never equal and can't be
put in order. Only one comparison is allowed at a time without brackets.

`SUMIF` and `COUNTIF` take a test in quotes: `=SUMIF(C2:C13,"half",D2:D13)`
adds the rents in column D on rows where column C says half, and
`=COUNTIF(I2:I13,">0")` counts the tenants who still owe. A test is a word
or value to match, such as `"half"` or `"2026-10-01"`, or a comparison and
a value, such as `">0"`, `">=£20"` or `"<>paid"`. It can also be a cell
holding the test. Words match ignoring capitals, `*` stands for any run of
characters and `?` for any one, so `"half*"` matches `Half plot`; write
`~*` or `~?` for the character itself. Cells that can't be compared with
the test, such as words against `">0"`, don't pass. A blank cell only
passes `""`, which counts blanks, or a `<>` test. The two ranges in `SUMIF`
must be the same size, and without the range to add it adds up the first.

Anything worked out from money is money too, so `=SUM(B2:B7)` over rents of
`£42.00` and `£11.50` shows `£53.50`. Formulas can write money as well:
`=B2-£5`. Two things aren't money: `COUNT`, and money divided by money,
which is a share of it and shows as a percentage, so `=B2/B9` shows `49.8%`.

Anything else worked out from a percentage is a percentage too, so `=B2+1%`
over a rate of `5%` shows `6%`, but money comes first: `=£200*5%` shows
`£10.00`. One percentage divided by another is a plain number. To show a
share of plain numbers as a percentage, multiply it by `100%`:
`=B2/B9*100%`. Percentages with up to two decimal places are shown in full,
such as `2.25%`; others are rounded to one place, such as `49.8%`.

`TODAY()` is the date on the computer working the sheet out, in its own
time zone, so the sheet shows different figures on different days. To work
it out as of another day, such as the AGM, give that date:
`ruled --today 2026-10-15 rents.csv`. For a payment not made yet, days
overdue up to today is `=IF(C2="",TODAY()-B2,C2-B2)`.

One date taken from another gives the days between them, so with the due
date in B2 and the day paid in C2, `=C2-B2` is the days late (negative if
early). Adding or taking away days gives a date: `=B2+28` is 28 days after
B2. `MIN` and `MAX` give the earliest and latest date, and `COUNT` counts
dates. If the paid cell is still blank, `=C2-B2` is blank too, rather than a
large negative number. Anything else with a date, such as adding two dates,
adding money to one or `SUM` of dates, gives `#VALUE!`.

Adding, subtracting and multiplying are exact in decimal, as on paper, so
pounds and pence add up to the penny however long the column is, for totals
up to 15 significant figures (just under ten trillion pounds). Dividing, `^`
and anything worked out from them are accurate to about 15 figures. They're
shown to at most ten decimal places, or to the penny for money, but later
formulas use the unrounded value, so round money that has been divided with
`ROUND(x, 2)`.

When a formula can't be worked out its cell shows an error code, and a line
under the grid says why:

| Code | Meaning |
|---|---|
| `#ERROR!` | the formula can't be read |
| `#NAME?` | there is no function with that name |
| `#VALUE!` | words used as a number, or a range outside a function |
| `#DIV/0!` | division by zero |
| `#NUM!` | the result is too large |
| `#CYCLE!` | the formula depends on its own value, such as a total inside its own range |
| `#QUOTE!` | a cell opens a double quote that doesn't close at the end of the cell |

Cells that use an errored cell show the same code.

When a quote doesn't close, the message gives the line it's on, for example
`the quote before 'Seed order, Kings,Su…' on line 14 has no closing quote`.
The rest of that line can't be read, so every cell from the quote to the end
of the row shows `#QUOTE!`, as do the figures worked out from them. The
lines after it are read as usual.
