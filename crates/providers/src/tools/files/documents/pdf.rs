use std::time::Instant;

use pdf_oxide::PdfDocument;

use super::Sheet;

pub(super) fn read(bytes: Vec<u8>, until: Instant) -> Result<String, String> {
    let broken = |_| "this PDF is broken and cannot be read".to_owned();
    let document = PdfDocument::from_bytes(bytes).map_err(broken)?;
    if document.is_encrypted() && !document.authenticate(b"").unwrap_or(false) {
        return Err("this PDF has a password. Ask the user for a copy without one".into());
    }
    let count = document.page_count().map_err(broken)?;
    let mut sheet = Sheet::new(until);
    let mut has_text = false;
    for page in 0..count {
        if sheet.is_full() {
            sheet.line(&format!("[pages {} to {count} are left out]", page + 1));
            break;
        }
        // One bad page does not spoil the others.
        let text = document.extract_text(page).unwrap_or_default();
        let is_empty = text.trim().is_empty();
        has_text |= !is_empty;
        let mark = match is_empty {
            true => format!("[page {}: no text, perhaps a picture]", page + 1),
            false => format!("[page {}]", page + 1),
        };
        sheet.line(&mark);
        text.lines().for_each(|line| sheet.line(line));
    }
    if !has_text {
        return Err(format!(
            "this PDF holds only pictures of its {count} pages, such as a scan, and no text that \
             can be read"
        ));
    }
    Ok(sheet.finish())
}
