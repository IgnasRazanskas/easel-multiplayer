//! Turns places in the file that was made of the scripts into places in the files of the game.

use serde::Deserialize;

#[derive(Deserialize)]
struct File {
    sources: Vec<String>,
    mappings: String,
    /// The sources that are of no interest to whoever writes the game, by their numbers.
    #[serde(default, alias = "x_google_ignoreList", rename = "ignoreList")]
    ignored: Vec<usize>,
}

struct Place {
    column: u32,
    source: usize,
    line: u32,
    source_column: u32,
}

pub struct SourceMap {
    sources: Vec<String>,
    ignored: Vec<usize>,
    lines: Vec<Vec<Place>>,
}

impl SourceMap {
    pub fn parse(text: &str) -> Option<Self> {
        let File {
            sources,
            mappings,
            ignored,
        } = serde_json::from_str(text).ok()?;
        let (mut source, mut line, mut source_column) = (0_i64, 0_i64, 0_i64);
        let lines = mappings.split(';').map(|segments| {
            let mut column = 0;
            let places = segments.split(',').filter_map(|segment| {
                let numbers = numbers_in(segment);
                let [first, a, b, c, ..] = numbers[..] else {
                    column += numbers.first().copied().unwrap_or(0);
                    return None;
                };
                column += first;
                source += a;
                line += b;
                source_column += c;
                Some(Place {
                    column: column as u32,
                    source: source as usize,
                    line: line as u32,
                    source_column: source_column as u32,
                })
            });
            places.collect()
        });
        let lines = lines.collect();
        Some(Self {
            sources,
            ignored,
            lines,
        })
    }

    /// Replaces each `<file>:<line>:<column>`, and leaves out the lines about ignored sources.
    pub fn locate(&self, stack: &str, file: &str) -> String {
        let file = format!("{file}:");
        let mut lines = Vec::new();
        for line in stack.lines() {
            let Some((before, place)) = line.split_once(&file) else {
                lines.push(line.to_string());
                continue;
            };
            let end = place
                .find(|c: char| !c.is_ascii_digit() && c != ':')
                .unwrap_or(place.len());
            let mut numbers = place[..end]
                .split(':')
                .filter_map(|n| n.parse::<u32>().ok());
            let (row, column) = (numbers.next().unwrap_or(1), numbers.next().unwrap_or(1));
            let Some((source, row, column)) = self.find(row, column) else {
                continue;
            };
            lines.push(format!("{before}{source}:{row}:{column}{}", &place[end..]));
        }
        lines.join("\n")
    }

    fn find(&self, line: u32, column: u32) -> Option<(&str, u32, u32)> {
        let places = self.lines.get(line.checked_sub(1)? as usize)?;
        let after = places.partition_point(|place| place.column < column.max(1));
        let place = places.get(after.checked_sub(1)?)?;
        if self.ignored.contains(&place.source) {
            return None;
        }
        Some((
            self.sources.get(place.source)?,
            place.line + 1,
            place.source_column + 1,
        ))
    }
}

/// Reads base64 numbers with variable lengths.
fn numbers_in(segment: &str) -> Vec<i64> {
    let mut numbers = Vec::new();
    let (mut value, mut shift) = (0_i64, 0);
    for byte in segment.bytes() {
        let digit = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            _ => 63,
        };
        value |= i64::from(digit & 31) << shift;
        shift += 5;
        if digit & 32 == 0 {
            numbers.push(if value & 1 == 1 {
                -(value >> 1)
            } else {
                value >> 1
            });
            (value, shift) = (0, 0);
        }
    }
    numbers
}
