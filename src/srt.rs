#[derive(Debug, Clone)]
pub struct Line {
    pub start: String,
    pub end: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Subtitles {
    pub lines: Vec<Line>,
}

impl Subtitles {
    pub fn new() -> Self {
        Subtitles { lines: Vec::new() }
    }

    #[inline]
    pub fn lines(&self) -> &Vec<Line> {
        &self.lines
    }

    pub fn parse(srt_content: &str) -> Result<Self, &'static str> {
        let mut subtitles = Subtitles::new();

        // State 0: Expecting Index (1, 2, 3...)
        // State 1: Expecting Time (00:00:00 --> 00:00:05)
        // State 2: Expecting Text
        let mut state = 0;

        let mut current_start = String::new();
        let mut current_end = String::new();
        let mut current_text_lines: Vec<String> = Vec::new();

        for line in srt_content.lines() {
            let line = line.trim();

            // If we hit an empty line...
            if line.is_empty() {
                // ...and we were collecting text, commit the block
                if state == 2 {
                    subtitles.add_line(
                        std::mem::take(&mut current_start),
                        std::mem::take(&mut current_end),
                        current_text_lines.join("\n"),
                    );
                    current_text_lines.clear();
                    state = 0; // Reset to look for the next index
                }
                // If we are in state 0 or 1, we simply ignore extra empty lines
                continue;
            }

            match state {
                0 => {
                    // We expect a numeric index.
                    // We check if it parses to u32, but we don't strictly need to store it
                    // as the struct relies on the vector order.
                    if line.parse::<u32>().is_ok() {
                        state = 1;
                    } else {
                        // If the file starts with a BOM or garbage, this might fail.
                        // For a strict parser, we error out.
                        return Err("Invalid format: Expected numeric index");
                    }
                }
                1 => {
                    // We expect the timestamp string: "00:00:00,000 --> 00:00:00,000"
                    if let Some((start, end)) = line.split_once("-->") {
                        current_start = start.trim().to_string();
                        current_end = end.trim().to_string();
                        state = 2;
                    } else {
                        return Err("Invalid format: Expected timestamp with '-->'");
                    }
                }
                2 => {
                    // We are collecting subtitle text
                    current_text_lines.push(line.to_string());
                }
                _ => unreachable!(),
            }
        }

        // If the file ended without a final newline, commit the last buffer
        if state == 2 && !current_text_lines.is_empty() {
            subtitles.add_line(current_start, current_end, current_text_lines.join("\n"));
        }

        Ok(subtitles)
    }

    pub fn add_line(&mut self, start: String, end: String, text: String) {
        self.lines.push(Line { start, end, text });
    }

    pub fn lines_count(&self) -> usize {
        self.lines.len()
    }

    pub fn generate(&self) -> String {
        let mut result = String::new();
        for (i, line) in self.lines.iter().enumerate() {
            result.push_str(&format!("{}\n", i + 1));
            result.push_str(&format!("{} --> {}\n", line.start, line.end));
            result.push_str(&format!("{}\n\n", line.text));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use crate::srt::Subtitles;

    #[test]
    fn test_fix() {
        let content = std::fs::read_to_string("output.srt").unwrap();
        let mut subtitle = Subtitles::parse(content.as_str()).unwrap();
        for i in 0..subtitle.lines_count() / 2 {
            subtitle.lines[i * 2].end = subtitle.lines[i * 2 + 1].end.clone();
        }
        std::fs::write("output.srt", subtitle.generate()).unwrap();
    }
}
