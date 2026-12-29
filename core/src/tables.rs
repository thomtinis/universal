use crate::tool::ToolError;
use calamine::{Data, DataRef, Reader, Xlsx, open_workbook_from_rs};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use rust_xlsxwriter::Workbook;
use std::io::Cursor;
use std::path::Path;

const MAX_CELLS: usize = 20_000_000;

pub struct Sheet {
    pub names: Vec<String>,
    pub csv: String,
}

pub fn xlsx_to_csv(bytes: Vec<u8>, sheet: usize) -> Result<Sheet, ToolError> {
    let failed = |error: calamine::XlsxError| ToolError::Table(error.to_string());
    let mut book: Xlsx<_> = open_workbook_from_rs(Cursor::new(bytes)).map_err(failed)?;
    let names = book.sheet_names();
    let name = names
        .get(sheet)
        .ok_or_else(|| ToolError::Table(format!("There are only {} sheets", names.len())))?;
    let mut reader = book.worksheet_cells_reader(name).map_err(failed)?;
    let mut csv = String::new();
    let mut position = (0, 0);
    let mut written = 0;
    while let Some(cell) = reader.next_cell().map_err(failed)? {
        if matches!(cell.get_value(), DataRef::Empty) {
            continue;
        }
        let (row, column) = cell.get_position();
        if (row, column) < position {
            return Err(ToolError::Table("The cells are out of order".into()));
        }
        while position.0 < row {
            csv.push_str("\r\n");
            position = (position.0 + 1, 0);
        }
        while position.1 < column {
            csv.push(',');
            position.1 += 1;
        }
        push_csv(&mut csv, &show_cell(cell.get_value().clone().into()));
        written += 1;
        if written > MAX_CELLS {
            return Err(ToolError::Table("The sheet has too many cells".into()));
        }
    }
    Ok(Sheet { csv, names })
}

fn show_cell(value: Data) -> String {
    match value {
        Data::DateTime(moment) if moment.is_datetime() => {
            moment.as_datetime().map_or_else(String::new, |moment| {
                let shown = moment.to_string();
                shown.strip_suffix(" 00:00:00").unwrap_or(&shown).to_owned()
            })
        }
        other => other.to_string(),
    }
}

fn push_csv(csv: &mut String, value: &str) {
    if value.contains([',', '"', '\n', '\r']) {
        csv.push('"');
        csv.push_str(&value.replace('"', "\"\""));
        csv.push('"');
    } else {
        csv.push_str(value);
    }
}

pub fn rows_to_xlsx(rows: &[Vec<String>], detect_numbers: bool) -> Result<Vec<u8>, ToolError> {
    let failed = |error: rust_xlsxwriter::XlsxError| ToolError::Table(error.to_string());
    let mut book = Workbook::new();
    let sheet = book.add_worksheet();
    for (row, cells) in (0..).zip(rows) {
        for (column, cell) in cells.iter().enumerate() {
            let column = u16::try_from(column)
                .map_err(|_| ToolError::Table("The table has too many columns".into()))?;
            match exact_number(cell).filter(|_| detect_numbers) {
                Some(number) => sheet.write_number(row, column, number),
                None => sheet.write_string(row, column, cell),
            }
            .map_err(failed)?;
        }
    }
    book.save_to_buffer().map_err(failed)
}

fn exact_number(cell: &str) -> Option<f64> {
    let number: f64 = cell.parse().ok()?;
    (number.is_finite() && number.to_string() == cell).then_some(number)
}

pub struct Page {
    pub csv: String,
    pub rows: i64,
}

fn open_database(path: &Path) -> Result<Connection, ToolError> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let database = Connection::open_with_flags(path, flags)?;
    database.pragma_update(None, "trusted_schema", false)?;
    Ok(database)
}

pub fn list_tables(path: &Path) -> Result<Vec<String>, ToolError> {
    let database = open_database(path)?;
    let mut statement = database.prepare(
        "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )?;
    let names = statement.query_map([], |row| row.get(0))?;
    Ok(names.collect::<Result<_, _>>()?)
}

pub fn read_table(
    path: &Path,
    table: &str,
    offset: u64,
    limit: Option<u64>,
) -> Result<Page, ToolError> {
    let database = open_database(path)?;
    let quoted = format!("\"{}\"", table.replace('"', "\"\""));
    let rows = database.query_row(&format!("SELECT count(*) FROM {quoted}"), [], |row| {
        row.get(0)
    })?;
    let limit = limit.map_or(-1, |limit| limit as i64);
    let mut statement = database.prepare(&format!(
        "SELECT * FROM {quoted} LIMIT {limit} OFFSET {offset}"
    ))?;
    let columns = statement.column_count();
    let mut csv = String::new();
    for (index, name) in statement.column_names().enumerate() {
        if index > 0 {
            csv.push(',');
        }
        push_csv(&mut csv, name);
    }
    let mut records = statement.query([])?;
    while let Some(record) = records.next()? {
        csv.push_str("\r\n");
        for index in 0..columns {
            if index > 0 {
                csv.push(',');
            }
            push_csv(&mut csv, &show_value(record.get_ref(index)?));
        }
    }
    Ok(Page { csv, rows })
}

fn show_value(value: ValueRef) -> String {
    match value {
        ValueRef::Null => String::new(),
        ValueRef::Integer(number) => number.to_string(),
        ValueRef::Real(number) => number.to_string(),
        ValueRef::Text(text) => String::from_utf8_lossy(text).into_owned(),
        ValueRef::Blob(bytes) => bytes.iter().map(|byte| format!("{byte:02x}")).collect(),
    }
}
