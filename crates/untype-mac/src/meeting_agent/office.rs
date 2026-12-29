//! Text out of Word, Excel and PowerPoint files (.docx, .xlsx, .pptx), read
//! straight from their XML parts.

use std::collections::{HashMap, HashSet};
use std::io::Read as _;
use std::path::Path;
use std::sync::LazyLock;

use regex::{Captures, Regex};

/// The failure's text, for the model.
pub type Failure = String;

macro_rules! pattern {
    ($pattern:expr) => {{
        static PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).expect("valid pattern"));
        &*PATTERN
    }};
}

// MARK: - ZIP

/// The small part of the ZIP format that Office files need: stored and
/// deflated entries, no encryption, no ZIP64.
struct ZipArchive {
    bytes: Vec<u8>,
    entries: HashMap<String, Entry>,
}

struct Entry {
    method: u16,
    compressed_size: usize,
    local_offset: usize,
}

const END_OF_DIRECTORY: u32 = 0x0605_4b50;
const DIRECTORY_ENTRY: u32 = 0x0201_4b50;
const LOCAL_ENTRY: u32 = 0x0403_4b50;
/// No part of a document is larger; a file made to exhaust the memory is.
const MAX_PART_BYTES: u64 = 256 << 20;

impl ZipArchive {
    fn new(bytes: Vec<u8>) -> Result<Self, Failure> {
        let corrupt = || "corrupt ZIP central directory".to_string();
        let u16_at = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
        let u32_at = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        let last = bytes.len().checked_sub(22);
        let end = last
            .and_then(|last| (last.saturating_sub(0xffff)..=last).rev().find(|at| u32_at(*at) == Some(END_OF_DIRECTORY)))
            .ok_or("not a ZIP file (no end-of-central-directory record)")?;
        let count = u16_at(end + 10).ok_or_else(corrupt)?;
        let start = u32_at(end + 16).ok_or_else(corrupt)?;
        if count == 0xffff || start == 0xffff_ffff {
            return Err("ZIP64 archives are not supported".to_string());
        }
        let mut entries = HashMap::new();
        let mut at = start as usize;
        for _ in 0..count {
            if u32_at(at) != Some(DIRECTORY_ENTRY) {
                return Err(corrupt());
            }
            let short = |offset: usize| u16_at(at + offset).map(usize::from).ok_or_else(corrupt);
            let long = |offset: usize| u32_at(at + offset).map(|value| value as usize).ok_or_else(corrupt);
            if short(8)? & 1 != 0 {
                let message = "encrypted ZIP entries are not supported (is the document password-protected?)";
                return Err(message.to_string());
            }
            let name_length = short(28)?;
            let name = bytes.get(at + 46..at + 46 + name_length).ok_or_else(corrupt)?;
            let entry = Entry { method: short(10)? as u16, compressed_size: long(20)?, local_offset: long(42)? };
            entries.insert(String::from_utf8_lossy(name).into_owned(), entry);
            at += 46 + name_length + short(30)? + short(32)?;
        }
        Ok(Self { bytes, entries })
    }

    fn has(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    fn text(&self, name: &str) -> Result<String, Failure> {
        let entry = self.entries.get(name).ok_or_else(|| format!("the archive has no entry \"{name}\""))?;
        let corrupt = || format!("corrupt ZIP local header for \"{name}\"");
        let header = self.bytes.get(entry.local_offset..).and_then(|rest| rest.get(..30)).ok_or_else(corrupt)?;
        if header[..4] != LOCAL_ENTRY.to_le_bytes() {
            return Err(corrupt());
        }
        let length = |at: usize| usize::from(u16::from_le_bytes([header[at], header[at + 1]]));
        let start = entry.local_offset + 30 + length(26) + length(28);
        let end = start.saturating_add(entry.compressed_size).min(self.bytes.len());
        let data = self.bytes.get(start..end).ok_or_else(corrupt)?;
        let mut part = Vec::new();
        match entry.method {
            0 => part.extend_from_slice(data),
            8 => {
                flate2::read::DeflateDecoder::new(data)
                    .take(MAX_PART_BYTES + 1)
                    .read_to_end(&mut part)
                    .map_err(|error| format!("\"{name}\" cannot be unpacked: {error}"))?;
                if part.len() as u64 > MAX_PART_BYTES {
                    return Err(format!("\"{name}\" is too large"));
                }
            }
            method => return Err(format!("unsupported ZIP compression method {method} for \"{name}\"")),
        }
        Ok(String::from_utf8_lossy(&part).into_owned())
    }
}

// MARK: - XML

fn decode_xml(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let character = |captures: &Captures, radix: u32| {
        let code = u32::from_str_radix(&captures[1], radix).ok().and_then(char::from_u32);
        code.map_or_else(|| captures[0].to_string(), String::from)
    };
    let text = pattern!("&#x([0-9a-fA-F]+);").replace_all(text, |captures: &Captures| character(captures, 16));
    let text = pattern!("&#([0-9]+);").replace_all(&text, |captures: &Captures| character(captures, 10));
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let start = format!("{name}=\"");
    tag.match_indices(&start).find_map(|(at, _)| {
        if !tag[..at].chars().next_back().is_none_or(char::is_whitespace) {
            return None;
        }
        let value = &tag[at + start.len()..];
        value.find('"').map(|end| decode_xml(&value[..end]))
    })
}

/// The first group of `pattern` in `text`.
fn first<'a>(pattern: &Regex, text: &'a str) -> Option<&'a str> {
    pattern.captures(text)?.get(1).map(|group| group.as_str())
}

/// The first groups of all matches, joined and decoded.
fn joined(pattern: &Regex, text: &str) -> String {
    pattern.captures_iter(text).map(|captures| decode_xml(&captures[1])).collect()
}

fn normalized(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

struct Relationship {
    id: String,
    target: String,
    kind: String,
}

/// The parts `part` refers to, their paths resolved against its own.
fn relationships(zip: &ZipArchive, part: &str) -> Result<Vec<Relationship>, Failure> {
    let (folder, name) = part.rsplit_once('/').unwrap_or((".", part));
    let file = normalized(&format!("{folder}/_rels/{name}.rels"));
    if !zip.has(&file) {
        return Ok(Vec::new());
    }
    let text = zip.text(&file)?;
    Ok(pattern!(r"<Relationship\s[^>]*>")
        .find_iter(&text)
        .filter_map(|tag| {
            let tag = tag.as_str();
            let (id, target) = (attribute(tag, "Id")?, attribute(tag, "Target")?);
            if attribute(tag, "TargetMode").as_deref() == Some("External") {
                return None;
            }
            let target = match target.strip_prefix('/') {
                Some(target) => target.to_string(),
                None => normalized(&format!("{folder}/{target}")),
            };
            Some(Relationship { id, target, kind: attribute(tag, "Type").unwrap_or_default() })
        })
        .collect())
}

fn target(relationships: &[Relationship], tag: &str) -> Option<String> {
    let id = attribute(tag, "r:id")?;
    relationships.iter().rev().find(|relationship| relationship.id == id).map(|found| found.target.clone())
}

// MARK: - Word

fn word_paragraph(xml: &str) -> String {
    let mut text = String::new();
    let runs = pattern!(r"<w:t(?:\s[^>]*)?>([^<]*)</w:t>|<w:tab/>|<w:br(?:\s[^>]*)?/>|<w:cr/>");
    for run in runs.captures_iter(xml) {
        match run.get(1) {
            Some(words) => text.push_str(&decode_xml(words.as_str())),
            None => text.push(if run[0].starts_with("<w:tab") { '\t' } else { '\n' }),
        }
    }
    text.trim().to_string()
}

/// Style id → heading level. Style ids are localised; the style's name is
/// always "heading N".
fn heading_styles(zip: &ZipArchive) -> Result<HashMap<String, usize>, Failure> {
    let mut styles = HashMap::new();
    if !zip.has("word/styles.xml") {
        return Ok(styles);
    }
    for style in pattern!(r"(?s)<w:style\s[^>]*>.*?</w:style>").find_iter(&zip.text("word/styles.xml")?) {
        let Some(id) = first(pattern!(r#"w:styleId="([^"]+)""#), style.as_str()) else {
            continue;
        };
        let name = first(pattern!(r#"<w:name\s+w:val="([^"]+)""#), style.as_str()).unwrap_or_default().to_lowercase();
        let level = match name.strip_prefix("heading ").and_then(|level| level.parse().ok()) {
            Some(level @ 1..=6) => level,
            _ if name == "title" => 1,
            _ => continue,
        };
        styles.insert(id.to_string(), level);
    }
    Ok(styles)
}

fn word_block(xml: &str, headings: &HashMap<String, usize>) -> String {
    let text = word_paragraph(xml);
    if text.is_empty() {
        return text;
    }
    let style = first(pattern!(r#"<w:pStyle\s+w:val="([^"]+)""#), xml).unwrap_or_default();
    if let Some(level) = headings.get(style) {
        return format!("{} {text}", "#".repeat(*level));
    }
    if xml.contains("<w:numPr>") { format!("- {text}") } else { text }
}

fn read_docx(zip: &ZipArchive) -> Result<String, Failure> {
    let xml = zip.text("word/document.xml")?;
    let body = first(pattern!(r"(?s)<w:body>(.*)</w:body>"), &xml).unwrap_or(&xml);
    let headings = heading_styles(zip)?;
    let paragraphs = pattern!(r"(?s)<w:p(?:\s[^>]*)?>.*?</w:p>");
    let mut lines = Vec::new();
    // Top-level blocks in order: tables (as rows of cells) and paragraphs.
    for block in pattern!(r"(?s)<w:tbl>.*?</w:tbl>|<w:p(?:\s[^>]*)?>.*?</w:p>").find_iter(body) {
        let block = block.as_str();
        if block.starts_with("<w:tbl>") {
            for row in pattern!(r"(?s)<w:tr(?:\s[^>]*)?>.*?</w:tr>").find_iter(block) {
                let cells: Vec<String> = pattern!(r"(?s)<w:tc>.*?</w:tc>")
                    .find_iter(row.as_str())
                    .map(|cell| {
                        let texts = paragraphs.find_iter(cell.as_str()).map(|paragraph| word_paragraph(paragraph.as_str()));
                        texts.filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" / ")
                    })
                    .collect();
                lines.push(format!("| {} |", cells.join(" | ")));
            }
            lines.push(String::new());
        } else {
            let line = word_block(block, &headings);
            if !line.is_empty() {
                lines.push(line);
            }
        }
    }
    Ok(pattern!(r"\n{3,}").replace_all(&lines.join("\n"), "\n\n").trim().to_string())
}

// MARK: - Excel

/// The last column of a sheet (XFD).
const MAX_COLUMNS: usize = 16_384;

fn column_number(reference: &str) -> usize {
    let letters = reference.bytes().take_while(u8::is_ascii_uppercase).take(4);
    let number = letters.fold(0, |number, letter| number * 26 + usize::from(letter - b'A') + 1);
    number.max(1)
}

/// A SpreadsheetML part with the prefixes of its elements removed: Excel
/// writes none, many reporting tools write `<x:row>`, `<x:c>`.
fn sheet_xml(zip: &ZipArchive, part: &str) -> Result<String, Failure> {
    let prefixes = pattern!(r"<(/?)[A-Za-z][A-Za-z0-9]*:([A-Za-z])");
    Ok(prefixes.replace_all(&zip.text(part)?, "<${1}${2}").into_owned())
}

/// Which cell styles (positions in cellXfs) show a date or a time.
fn date_styles(zip: &ZipArchive) -> Result<HashSet<usize>, Failure> {
    if !zip.has("xl/styles.xml") {
        return Ok(HashSet::new());
    }
    let xml = sheet_xml(zip, "xl/styles.xml")?;
    let number = |tag: &str| attribute(tag, "numFmtId").and_then(|id| id.parse::<u32>().ok()).unwrap_or(0);
    let custom: HashMap<u32, String> = pattern!(r"<numFmt\s[^>]*>")
        .find_iter(&xml)
        .map(|tag| (number(tag.as_str()), attribute(tag.as_str(), "formatCode").unwrap_or_default()))
        .collect();
    let formats = first(pattern!(r"(?s)<cellXfs[^>]*>(.*?)</cellXfs>"), &xml).unwrap_or_default();
    Ok(pattern!(r"<xf\s[^>]*>")
        .find_iter(formats)
        .enumerate()
        .filter(|(_, tag)| {
            let id = number(tag.as_str());
            matches!(id, 14..=22 | 45..=47)
                || custom.get(&id).is_some_and(|code| {
                    let code = pattern!(r#""[^"]*"|\[[^\]]*\]|\\."#).replace_all(code, "");
                    code.to_lowercase().contains(['d', 'm', 'y', 'h', 's'])
                })
        })
        .map(|(index, _)| index)
        .collect())
}

/// An Excel serial day number as an ISO date, with the time when it has one.
fn excel_date(serial: f64) -> Option<String> {
    let ms = ((serial - 25569.0) * 86_400_000.0).round();
    let time = jiff::Timestamp::from_millisecond(ms as i64).ok()?;
    let format = if serial.fract() == 0.0 { "%Y-%m-%d" } else { "%Y-%m-%d %H:%M:%S" };
    Some(time.strftime(format).to_string())
}

fn cell_value(tag: &str, inner: &str, shared: &[String], dates: &HashSet<usize>) -> String {
    let texts = pattern!(r"<t(?:\s[^>]*)?>([^<]*)</t>");
    let kind = attribute(tag, "t");
    let value = first(pattern!(r"<v(?:\s[^>]*)?>([^<]*)</v>"), inner);
    match (kind.as_deref(), value) {
        (Some("s"), value) => {
            value.and_then(|index| shared.get(index.trim().parse::<usize>().ok()?)).cloned().unwrap_or_default()
        }
        (Some("inlineStr"), _) => joined(texts, inner),
        (Some("b"), value) => if value == Some("1") { "TRUE" } else { "FALSE" }.to_string(),
        // A formula that was never calculated (a tool wrote the file): the formula.
        (_, None) => match first(pattern!(r"<f(?:\s[^>]*)?>([^<]*)</f>"), inner) {
            Some(formula) if !formula.is_empty() => format!("={}", decode_xml(formula)),
            _ => String::new(),
        },
        (kind, Some(value)) => {
            let value = decode_xml(value);
            let is_date = kind.is_none()
                && attribute(tag, "s").and_then(|style| style.parse().ok()).is_some_and(|style| dates.contains(&style))
                && pattern!(r"^[0-9]+(\.[0-9]+)?$").is_match(&value);
            is_date.then(|| excel_date(value.parse().ok()?)).flatten().unwrap_or(value)
        }
    }
}

fn read_xlsx(zip: &ZipArchive, max_rows: usize) -> Result<String, Failure> {
    let mut shared = Vec::new();
    if zip.has("xl/sharedStrings.xml") {
        let xml = sheet_xml(zip, "xl/sharedStrings.xml")?;
        for item in pattern!(r"(?s)<si>(.*?)</si>|<si/>").captures_iter(&xml) {
            let inner = item.get(1).map_or("", |inner| inner.as_str());
            let inner = pattern!(r"(?s)<rPh.*?</rPh>").replace_all(inner, "");
            shared.push(joined(pattern!(r"<t(?:\s[^>]*)?>([^<]*)</t>"), &inner));
        }
    }
    let dates = date_styles(zip)?;
    let parts = relationships(zip, "xl/workbook.xml")?;
    let mut sheets = Vec::new();
    for tag in pattern!(r"<sheet\s[^>]*>").find_iter(&sheet_xml(zip, "xl/workbook.xml")?) {
        let name = attribute(tag.as_str(), "name").unwrap_or_default();
        let Some(part) = target(&parts, tag.as_str()).filter(|part| zip.has(part)) else {
            continue;
        };
        let xml = sheet_xml(zip, &part)?;
        let mut lines = Vec::new();
        let mut count = 0;
        for row in pattern!(r"(?s)<row(?:\s[^>]*)?>(.*?)</row>").captures_iter(&xml) {
            count += 1;
            if lines.len() >= max_rows {
                continue;
            }
            let mut cells: Vec<String> = Vec::new();
            for cell in pattern!(r"(?s)<c(\s[^>]*?)?(?:/>|>(.*?)</c>)").captures_iter(&row[1]) {
                let tag = cell.get(1).map_or("", |tag| tag.as_str());
                let column = column_number(&attribute(tag, "r").unwrap_or_default());
                if column > MAX_COLUMNS {
                    continue;
                }
                let value = cell_value(tag, cell.get(2).map_or("", |inner| inner.as_str()), &shared, &dates);
                if cells.len() < column {
                    cells.resize(column, String::new());
                }
                cells[column - 1] = pattern!(r"[\t\r\n]+").replace_all(&value, " ").into_owned();
            }
            let tag = row[0].split('>').next().unwrap_or_default();
            let number = first(pattern!(r#"\sr="([0-9]+)""#), tag).map_or_else(|| count.to_string(), str::to_string);
            lines.push(format!("{number}\t{}", cells.join("\t").trim_end()));
        }
        if count > lines.len() {
            let hidden = count - lines.len();
            lines.push(format!("[{hidden} more row(s) not shown]"));
        }
        sheets.push(format!(
            "## Sheet \"{name}\" ({count} row(s); first column is the row number, cells are tab-separated)\n{}",
            lines.join("\n")
        ));
    }
    Ok(sheets.join("\n\n"))
}

// MARK: - PowerPoint

fn drawing_paragraphs(xml: &str) -> String {
    let mut paragraphs = Vec::new();
    for paragraph in pattern!(r"(?s)<a:p>(.*?)</a:p>").captures_iter(xml) {
        let mut text = String::new();
        for run in pattern!(r"<a:t>([^<]*)</a:t>|<a:br(?:\s[^>]*)?/>").captures_iter(&paragraph[1]) {
            match run.get(1) {
                Some(words) => text.push_str(&decode_xml(words.as_str())),
                None => text.push('\n'),
            }
        }
        if !text.trim().is_empty() {
            paragraphs.push(text.trim().to_string());
        }
    }
    paragraphs.join("\n")
}

fn read_pptx(zip: &ZipArchive) -> Result<String, Failure> {
    let parts = relationships(zip, "ppt/presentation.xml")?;
    let presentation = zip.text("ppt/presentation.xml")?;
    let list = first(pattern!(r"(?s)<p:sldIdLst>(.*?)</p:sldIdLst>"), &presentation).unwrap_or_default();
    let mut slides = Vec::new();
    for tag in pattern!(r"<p:sldId\s[^>]*>").find_iter(list) {
        let Some(part) = target(&parts, tag.as_str()).filter(|part| zip.has(part)) else {
            continue;
        };
        let related = relationships(zip, &part)?;
        let notes_part = related.into_iter().find(|related| related.kind.ends_with("/notesSlide"));
        let mut notes = String::new();
        if let Some(notes_part) = notes_part.filter(|part| zip.has(&part.target)) {
            // The notes page repeats the slide's number in a shape of its own.
            let xml = zip.text(&notes_part.target)?;
            let xml = pattern!(r"(?s)<p:sp>.*?</p:sp>").replace_all(&xml, |shape: &Captures| {
                let is_number = pattern!(r#"<p:ph\s[^>]*type="sldNum""#).is_match(&shape[0]);
                if is_number { String::new() } else { shape[0].to_string() }
            });
            notes = drawing_paragraphs(&xml);
        }
        let text = drawing_paragraphs(&zip.text(&part)?);
        let text = if text.is_empty() { "(no text)" } else { &text };
        let notes = if notes.is_empty() { notes } else { format!("\n\nNotes:\n{notes}") };
        slides.push(format!("## Slide {}\n{text}{notes}", slides.len() + 1));
    }
    Ok(slides.join("\n\n"))
}

/// The text of a Word, Excel or PowerPoint file; at most `max_rows` rows of
/// each sheet.
pub fn read_office(path: &Path, max_rows: usize) -> Result<String, Failure> {
    let extension = path.extension().map(|extension| extension.to_string_lossy().to_lowercase()).unwrap_or_default();
    let zip = ZipArchive::new(std::fs::read(path).map_err(|error| error.to_string())?)?;
    match extension.as_str() {
        "docx" | "dotx" => read_docx(&zip),
        "xlsx" | "xlsm" => read_xlsx(&zip, max_rows),
        "pptx" | "potx" => read_pptx(&zip),
        _ => Err(format!("unsupported Office file type \".{extension}\"")),
    }
}
