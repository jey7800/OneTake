//! A deliberately small Markdown subset. No links, HTML, external files or images.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Body,
    Bold,
    Heading,
}
#[derive(Debug)]
pub struct Run {
    pub x: i32,
    pub y: i32,
    pub text: Vec<u16>,
    pub face: Face,
}
#[derive(Default)]
pub struct Layout {
    pub runs: Vec<Run>,
    pub height: i32,
}

impl Layout {
    pub fn build(
        script: &str,
        width: i32,
        font: i32,
        measure: impl Fn(Face, &[u16]) -> i32,
    ) -> Self {
        let mut runs = Vec::new();
        let mut y = 0;
        for raw in script.lines() {
            let mut line = raw.trim();
            if line.is_empty() {
                y += font * 3 / 4;
                continue;
            }
            let mut heading = false;
            for prefix in ["# ", "## ", "### "] {
                if let Some(t) = line.strip_prefix(prefix) {
                    line = t;
                    heading = true;
                    break;
                }
            }
            let mut list = false;
            for prefix in ["- ", "* ", "+ ", "• "] {
                if let Some(t) = line.strip_prefix(prefix) {
                    line = t;
                    list = true;
                    break;
                }
            }
            let indent = if list { font } else { 0 };
            if list {
                runs.push(Run {
                    x: 0,
                    y,
                    text: vec![0x2022],
                    face: Face::Heading,
                });
            }
            let mut x = indent;
            let mut bold = false;
            let height = if heading {
                font * 17 / 10
            } else {
                font * 14 / 10
            };
            let space = measure(Face::Body, &[32]);
            for word in line.split_whitespace() {
                let mut pieces = Vec::new();
                for (i, piece) in word.split("**").enumerate() {
                    if i > 0 {
                        bold = !bold
                    }
                    if piece.is_empty() {
                        continue;
                    }
                    let face = if heading {
                        Face::Heading
                    } else if bold {
                        Face::Bold
                    } else {
                        Face::Body
                    };
                    let text = piece.encode_utf16().collect::<Vec<_>>();
                    let w = measure(face, &text);
                    pieces.push((face, piece, text, w));
                }
                if x > indent {
                    if x + space + pieces.iter().map(|p| p.3).sum::<i32>() > width {
                        x = indent;
                        y += height
                    } else {
                        x += space
                    }
                }
                for (face, piece, text, w) in pieces {
                    if w > width - x {
                        // Split an unbroken URL or token only at Unicode scalar boundaries.
                        for ch in piece.chars() {
                            let text = ch.encode_utf16(&mut [0; 2]).to_vec();
                            let w = measure(face, &text);
                            if x > indent && x + w > width {
                                x = indent;
                                y += height
                            }
                            runs.push(Run { x, y, text, face });
                            x += w;
                        }
                    } else {
                        runs.push(Run { x, y, text, face });
                        x += w;
                    }
                }
            }
            y += height + font / 4;
        }
        Self { runs, height: y }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn markup_and_wrapping() {
        let l = Layout::build("# Intro\r\n- **Hello world**!\n\nPlain", 70, 12, |_, s| {
            s.len() as i32 * 8
        });
        let runs = &l.runs;
        assert_eq!(runs[0].face, Face::Heading);
        assert_eq!(runs[1].text, [0x2022]);
        assert_eq!(runs[2].face, Face::Bold);
        assert_eq!(runs[3].face, Face::Bold);
        assert!(runs[3].y > runs[2].y);
        assert_eq!(runs[2].x, runs[3].x);
        assert_eq!(runs[4].face, Face::Body);
        assert_eq!(runs[5].x, 0);
    }
    #[test]
    fn long_unicode_word() {
        let l = Layout::build("démo🎙démo", 30, 10, |_, s| s.len() as i32 * 7);
        assert!(
            l.runs
                .iter()
                .all(|r| String::from_utf16(&r.text).is_ok() && r.x < 30)
        );
        assert!(l.height > 20);
    }
}
