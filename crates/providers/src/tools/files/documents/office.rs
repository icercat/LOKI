//! Word, PowerPoint and Excel files: XML in a ZIP archive.

use std::{
    io::{self, Cursor, Read},
    time::Instant,
};

use calamine::{Data, DataRef, Reader as _, Xlsx};
use quick_xml::{Reader, events::Event};
use zip::ZipArchive;

use super::{MAX_TEXT_BYTES, Sheet};

/// Unpacked, all parts together. A small archive can claim to hold anything.
const MAX_UNPACKED_BYTES: u64 = 200 * 1024 * 1024;
const MAX_PARTS: usize = 20_000;
/// Cells may lie anywhere, so empty ones beyond this are not written out.
const MAX_GAP: u32 = 30;

type Archive<'a> = ZipArchive<Cursor<&'a [u8]>>;

fn broken(_: impl std::fmt::Display) -> String {
    "this Office file is broken and cannot be read".into()
}

/// Unpacks everything once and throws it away: what an archive says about its
/// size need not be true.
fn is_bomb(archive: &mut Archive) -> bool {
    if archive.len() > MAX_PARTS {
        return true;
    }
    let mut left = MAX_UNPACKED_BYTES;
    (0..archive.len()).any(|index| {
        let Ok(part) = archive.by_index(index) else {
            return false;
        };
        // A broken part is met again when it is needed.
        let mut part = part.take(left + 1);
        let _ = io::copy(&mut part, &mut io::sink());
        let is_too_much = part.limit() == 0;
        left = part.limit().saturating_sub(1);
        is_too_much
    })
}

fn unpack(archive: &mut Archive, name: &str) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let part = archive.by_name(name).map_err(broken)?;
    part.take(MAX_UNPACKED_BYTES)
        .read_to_end(&mut bytes)
        .map_err(broken)?;
    Ok(bytes)
}

/// The names of all `<start><number>.xml`, by number.
fn numbered(archive: &Archive, start: &str) -> Vec<(u32, String)> {
    let number = |name: &str| -> Option<u32> {
        let digits = name.strip_prefix(start)?.strip_suffix(".xml")?;
        digits.parse().ok()
    };
    let mut names: Vec<_> = archive
        .file_names()
        .filter_map(|name| {
            let name = name.ok()?;
            Some((number(&name)?, name.into_owned()))
        })
        .collect();
    names.sort_unstable();
    names
}

/// Word and PowerPoint name what matters here alike: `t` holds text, `p` is a
/// paragraph, `tr` and `tc` are the rows and cells of a table.
fn write_words(xml: &[u8], sheet: &mut Sheet) -> Result<(), String> {
    let mut reader = Reader::from_reader(xml);
    let mut line = String::new();
    // How deep we are in text, in cells, and in copies for older programs.
    let (mut texts, mut cells, mut copies) = (0_u32, 0_u32, 0_u32);
    loop {
        match reader.read_event().map_err(broken)? {
            Event::Start(tag) => match tag.local_name().as_ref() {
                "t" => texts += 1,
                "tc" => cells += 1,
                "Fallback" => copies += 1,
                _ => {}
            },
            Event::Empty(tag) if copies == 0 => match tag.local_name().as_ref() {
                "tab" => line.push('\t'),
                "br" | "cr" => line.push('\n'),
                "numPr" | "buAutoNum" => line.push_str("- "),
                _ => {}
            },
            Event::Text(text) if texts > 0 && copies == 0 => {
                line.push_str(&text);
            }
            Event::GeneralRef(name) if texts > 0 && copies == 0 => {
                line.push_str(&spelled_out(&name));
            }
            Event::End(tag) => match tag.local_name().as_ref() {
                "t" => texts = texts.saturating_sub(1),
                "Fallback" => copies = copies.saturating_sub(1),
                "tc" => {
                    cells = cells.saturating_sub(1);
                    // In place: a row can have very many.
                    line.truncate(line.trim_end().len());
                    line.push_str(" | ");
                }
                "p" if cells > 0 => line.push(' '),
                "p" | "tr" => end_line(&mut line, sheet),
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
        if sheet.is_full() || line.len() > MAX_TEXT_BYTES {
            break;
        }
    }
    sheet.line(&line);
    Ok(())
}

fn end_line(line: &mut String, sheet: &mut Sheet) {
    let done = std::mem::take(line);
    let done = done.trim_end().trim_end_matches(" |");
    done.split('\n').for_each(|line| sheet.line(line));
}

/// `&amp;`, `&#20320;` and the like.
fn spelled_out(name: &quick_xml::events::BytesRef) -> String {
    if let Ok(Some(char)) = name.resolve_char_ref() {
        return char.into();
    }
    let known = quick_xml::escape::resolve_predefined_entity(name);
    known.unwrap_or_default().into()
}

fn read_word(archive: &mut Archive, until: Instant) -> Result<String, String> {
    let mut sheet = Sheet::new(until);
    write_words(&unpack(archive, "word/document.xml")?, &mut sheet)?;
    if archive.index_for_name("word/footnotes.xml").is_some() {
        let mut notes = Sheet::new(until);
        write_words(&unpack(archive, "word/footnotes.xml")?, &mut notes)?;
        if !notes.text.trim().is_empty() {
            sheet.line("[footnotes]");
            notes.text.lines().for_each(|line| sheet.line(line));
        }
    }
    Ok(sheet.finish())
}

fn read_slides(archive: &mut Archive, until: Instant) -> Result<String, String> {
    let mut sheet = Sheet::new(until);
    for (number, name) in numbered(archive, "ppt/slides/slide") {
        if sheet.is_full() {
            break;
        }
        sheet.line(&format!("[slide {number}]"));
        write_words(&unpack(archive, &name)?, &mut sheet)?;
    }
    Ok(sheet.finish())
}

fn cell(value: &DataRef) -> String {
    match Data::from(value.clone()) {
        Data::DateTime(time) if time.is_datetime() => {
            let (year, month, day, hour, minute, second, _) = time.to_ymd_hms_milli();
            match (time.as_f64() < 1.0, hour, minute, second) {
                (true, ..) => format!("{hour:02}:{minute:02}:{second:02}"),
                (_, 0, 0, 0) => format!("{year}-{month:02}-{day:02}"),
                _ => format!("{year}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"),
            }
        }
        value => value.to_string().replace(['\n', '\r'], " "),
    }
}

/// Cell by cell, because a whole sheet in memory has room for every cell
/// between the first and the last, which can be billions.
fn read_table(bytes: &[u8], until: Instant) -> Result<String, String> {
    let mut book: Xlsx<_> = Xlsx::new(Cursor::new(bytes)).map_err(broken)?;
    let mut sheet = Sheet::new(until);
    for name in book.sheet_names() {
        // Charts have no cells.
        let Ok(mut cells) = book.worksheet_cells_reader(&name) else {
            continue;
        };
        sheet.line(&format!("[sheet {name}]"));
        let (mut row, mut column, mut line) = (0, 0, String::new());
        while let Some(next) = cells.next_cell().map_err(broken)? {
            let (at_row, at_column) = next.get_position();
            if at_row != row {
                sheet.line(&std::mem::take(&mut line));
                // Empty rows keep their place, so that a row can be found again.
                if at_row > row.saturating_add(1) && !sheet.text.is_empty() {
                    sheet.line(&format!("[row {}]", at_row.saturating_add(1)));
                }
                (row, column) = (at_row, 0);
            }
            if matches!(next.get_value(), DataRef::Empty) {
                continue;
            }
            let gap = at_column.saturating_sub(column);
            line.push_str(&" | ".repeat(gap.min(MAX_GAP) as usize));
            line.push_str(&cell(next.get_value()));
            column = at_column;
            if sheet.is_full() || line.len() > MAX_TEXT_BYTES {
                return Ok(sheet.finish());
            }
        }
        sheet.line(&line);
    }
    Ok(sheet.finish())
}

pub(super) fn read(bytes: &[u8], until: Instant) -> Result<String, String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(broken)?;
    let has = |name: &str| archive.index_for_name(name).is_some();
    let (is_word, is_table) = (has("word/document.xml"), has("xl/workbook.xml"));
    let is_slides = has("ppt/presentation.xml");
    if !is_word && !is_table && !is_slides {
        return Err("this is an archive or another kind of file that cannot be read".into());
    }
    if is_bomb(&mut archive) {
        return Err("this file is too large once it is unpacked".into());
    }
    if is_word {
        read_word(&mut archive, until)
    } else if is_slides {
        read_slides(&mut archive, until)
    } else {
        read_table(bytes, until)
    }
}
