use std::io::{Cursor, Write};

use zip::{ZipWriter, write::SimpleFileOptions};

use super::*;

fn archive(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in parts {
        writer
            .start_file(*name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(content.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// A PDF of one page. `font` and what follows are objects 5, 6 and so on.
pub(in crate::tools::files) fn pdf(content: &str, resources: &str, more: &[&str]) -> Vec<u8> {
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R \
         /Resources << {resources} >> >>"
    );
    let content = format!(
        "<< /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    );
    let first = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        &page,
        &content,
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut table = String::from("0000000000 65535 f \n");
    let objects: Vec<_> = first.iter().chain(more).collect();
    for (index, object) in objects.iter().enumerate() {
        table.push_str(&format!("{:010} 00000 n \n", out.len()));
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
    }
    let (start, size) = (out.len(), objects.len() + 1);
    out.push_str(&format!(
        "xref\n0 {size}\n{table}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n"
    ));
    out.into_bytes()
}

const FONT: &str = "/Font << /F1 5 0 R >>";
const HELVETICA: &str = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";

async fn read_now(bytes: Vec<u8>) -> Result<String, String> {
    assert!(is_document(&bytes));
    read_apart(bytes).await
}

#[tokio::test]
async fn a_pdf_is_read_page_by_page() {
    let plain = pdf(
        "BT /F1 14 Tf 72 720 Td (Hello Loki) Tj ET",
        FONT,
        &[HELVETICA],
    );
    assert_eq!(read_now(plain).await.unwrap(), "[page 1]\nHello Loki\n");

    // Offices in Taiwan make these: a font that is not in the file, with text
    // in the encoding of old Windows.
    let bytes = encoding_rs::BIG5.encode("臺北市政府公文").0;
    let content = format!("BT /F1 14 Tf 72 720 Td <{}> Tj ET", hex::encode(bytes));
    let old = pdf(
        &content,
        FONT,
        &[
            "<< /Type /Font /Subtype /Type0 /BaseFont /MingLiU /Encoding /ETen-B5-H \
             /DescendantFonts [6 0 R] >>",
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /MingLiU /CIDSystemInfo \
             << /Registry (Adobe) /Ordering (CNS1) /Supplement 0 >> /DW 1000 >>",
        ],
    );
    assert_eq!(read_now(old).await.unwrap(), "[page 1]\n臺北市政府公文\n");
}

#[tokio::test]
async fn a_scan_and_a_broken_pdf_say_so() {
    let scan = pdf(
        "q 595 0 0 842 0 0 cm /I Do Q",
        "/XObject << /I 5 0 R >>",
        &[
            "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray \
           /BitsPerComponent 8 /Length 1 >>\nstream\nx\nendstream",
        ],
    );
    let problem = read_now(scan).await.unwrap_err();
    assert!(
        problem.contains("only pictures of its 1 pages"),
        "{problem}"
    );
    let problem = read_now(b"%PDF-1.7\nnothing".to_vec()).await.unwrap_err();
    assert!(problem.contains("broken"), "{problem}");
}

#[tokio::test]
async fn a_pdf_that_contains_itself_ends_nothing() {
    let form = "<< /Type /XObject /Subtype /Form /BBox [0 0 595 842] /Length 13 \
        /Resources << /XObject << /X 6 0 R >> >> >>\nstream\n/X Do /X Do  \nendstream";
    let endless = pdf(
        "BT /F1 14 Tf 72 720 Td (top) Tj ET /X Do",
        &format!("{FONT} /XObject << /X 6 0 R >>"),
        &[HELVETICA, form],
    );
    assert!(read_now(endless).await.unwrap().contains("top"));
}

#[tokio::test]
async fn a_word_file_keeps_its_paragraphs_and_tables() {
    let document = "<w:document xmlns:w='w' xmlns:mc='mc'><w:body>\
        <w:p><w:r><w:t>會議</w:t></w:r><w:r><w:t xml:space='preserve'> A &amp; B&#33;</w:t></w:r></w:p>\
        <w:p><w:pPr><w:numPr/></w:pPr><w:r><w:t>第一點</w:t><w:tab/><w:t>x</w:t></w:r></w:p>\
        <w:p><mc:AlternateContent><mc:Choice><w:t>once</w:t></mc:Choice>\
        <mc:Fallback><w:t>twice</w:t></mc:Fallback></mc:AlternateContent>\
        <w:del><w:r><w:delText>gone</w:delText></w:r></w:del></w:p>\
        <w:tbl><w:tr><w:tc><w:p><w:r><w:t>品名</w:t></w:r></w:p></w:tc>\
        <w:tc><w:p><w:r><w:t>數量</w:t></w:r></w:p></w:tc></w:tr></w:tbl>\
        </w:body></w:document>";
    let notes = "<w:footnotes xmlns:w='w'><w:p><w:t>來源</w:t></w:p></w:footnotes>";
    let file = archive(&[
        ("word/document.xml", document),
        ("word/footnotes.xml", notes),
    ]);
    assert_eq!(
        read_now(file).await.unwrap(),
        "會議 A & B!\n- 第一點\tx\nonce\n品名 | 數量\n\n[footnotes]\n來源\n\n"
    );
}

#[tokio::test]
async fn slides_come_in_order() {
    let slide =
        |text: &str| format!("<p:sld xmlns:p='p' xmlns:a='a'><a:p><a:t>{text}</a:t></a:p></p:sld>");
    let file = archive(&[
        ("ppt/presentation.xml", "<p:presentation xmlns:p='p'/>"),
        ("ppt/slides/slide10.xml", &slide("ten")),
        ("ppt/slides/slide2.xml", &slide("two")),
        ("ppt/slides/_rels/slide2.xml.rels", "<x/>"),
    ]);
    let text = read_now(file).await.unwrap();
    assert_eq!(text, "[slide 2]\ntwo\n\n[slide 10]\nten\n\n");
}

fn workbook(sheet: &str) -> Vec<u8> {
    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    const LINKS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
    archive(&[
        (
            "_rels/.rels",
            &format!(
                "<Relationships xmlns='{PACKAGE}'><Relationship Id='rId1' \
                 Type='{LINKS}/officeDocument' Target='xl/workbook.xml'/></Relationships>"
            ),
        ),
        (
            "xl/workbook.xml",
            &format!(
                "<workbook xmlns='{MAIN}' xmlns:r='{LINKS}'><sheets>\
                 <sheet name='訂單' sheetId='1' r:id='rId1'/></sheets></workbook>"
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            &format!(
                "<Relationships xmlns='{PACKAGE}'><Relationship Id='rId1' \
                 Type='{LINKS}/worksheet' Target='worksheets/sheet1.xml'/></Relationships>"
            ),
        ),
        (
            "xl/styles.xml",
            &format!(
                "<styleSheet xmlns='{MAIN}'><cellXfs count='2'><xf numFmtId='0'/>\
                 <xf numFmtId='14'/></cellXfs></styleSheet>"
            ),
        ),
        (
            "xl/worksheets/sheet1.xml",
            &format!("<worksheet xmlns='{MAIN}'><sheetData>{sheet}</sheetData></worksheet>"),
        ),
    ])
}

#[tokio::test]
async fn a_table_keeps_its_columns_and_dates() {
    let file = workbook(
        "<row r='1'><c r='A1' t='inlineStr'><is><t>日期</t></is></c>\
         <c r='C1' t='inlineStr'><is><t>金額</t></is></c></row>\
         <row r='2'><c r='A2' s='1'><v>46380</v></c><c r='C2'><v>1250.5</v></c></row>\
         <row r='9'><c r='A9' t='b'><v>1</v></c></row>",
    );
    assert_eq!(
        read_now(file).await.unwrap(),
        "[sheet 訂單]\n日期 |  | 金額\n2026-12-24 |  | 1250.5\n[row 9]\ntrue\n"
    );
}

#[tokio::test]
async fn two_cells_far_apart_take_no_room() {
    let file = workbook(
        "<row r='1'><c r='A1'><v>1</v></c></row>\
         <row r='1048576'><c r='XFD1048576'><v>2</v></c></row>",
    );
    let text = read_now(file).await.unwrap();
    assert!(text.ends_with("| 2\n") && text.len() < 200, "{text}");
}

#[test]
fn a_bomb_is_not_unpacked() {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file("word/document.xml", SimpleFileOptions::default())
        .unwrap();
    let room = vec![b' '; 1024 * 1024];
    (0..210).for_each(|_| writer.write_all(&room).unwrap());
    let bomb = writer.finish().unwrap().into_inner();
    assert!(bomb.len() < 1024 * 1024);
    assert!(read(bomb).unwrap_err().contains("too large"));
}

#[test]
fn other_files_say_what_they_are() {
    for (bytes, expected) in [
        (OLD_OFFICE_MARK.to_vec(), "old Office file"),
        (b"\x89PNG\r\n\x1a\n\0".to_vec(), "picture"),
        (archive(&[("a.txt", "x")]), "archive"),
        (b"\0\x01\x02".to_vec(), "not a text file"),
    ] {
        let problem = read(bytes).unwrap_err();
        assert!(problem.contains(expected), "{problem}");
    }
    // Source code may well mention the mark of a PDF.
    let code = b"if bytes.starts_with(\"%PDF-\")".to_vec();
    assert!(!is_document(&code) && read(code).is_ok());
}

#[tokio::test]
async fn a_row_with_very_many_cells_is_read_in_one_go() {
    let cells = "<w:tc><w:p><w:t>x</w:t></w:p></w:tc>".repeat(300_000);
    let document = format!("<w:document xmlns:w='w'><w:tr>{cells}</w:tr></w:document>");
    let begun = std::time::Instant::now();
    let text = read_now(archive(&[("word/document.xml", &document)]));
    assert!(text.await.unwrap().starts_with("x | x | x"));
    assert!(
        begun.elapsed() < Duration::from_secs(12),
        "{:?}",
        begun.elapsed()
    );
}

#[test]
fn what_takes_too_long_is_cut_and_says_so() {
    let row = "<w:tc><w:p><w:t>x</w:t></w:p></w:tc>".repeat(100);
    let document = format!("<w:document xmlns:w='w'><w:tr>{row}</w:tr></w:document>");
    let file = archive(&[("word/document.xml", &document)]);
    let late = Instant::now() - Duration::from_secs(1);
    let text = office::read(&file, late).unwrap();
    assert_eq!(text, "[the rest is left out]\n");
    let table = workbook("<row r='1'><c r='A1'><v>1</v></c></row>");
    assert!(!office::read(&table, late).unwrap().contains('1'));
}

#[tokio::test]
async fn a_document_that_hangs_does_not_stop_the_others() {
    let desk = Desk::new(Duration::from_millis(50));
    let hang = |_: Vec<u8>| -> Result<String, String> {
        std::thread::sleep(Duration::from_secs(2));
        Ok("late".into())
    };
    let fine = |_: Vec<u8>| Ok("read".to_owned());
    for number in 1..=MOST_STUCK {
        let problem = desk.read(vec![number as u8], hang).await.unwrap_err();
        assert!(problem.contains("too long"), "{problem}");
        // The same one again costs no other place.
        let again = desk.read(vec![number as u8], fine).await.unwrap_err();
        assert!(again.contains("too long"), "{again}");
        if number < MOST_STUCK {
            assert_eq!(desk.read(vec![0], fine).await.as_deref(), Ok("read"));
        }
    }
    let problem = desk.read(vec![0], fine).await.unwrap_err();
    assert!(problem.contains("started again"), "{problem}");
    // They end after all, and everything goes on.
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(desk.read(vec![0], fine).await.as_deref(), Ok("read"));
}
