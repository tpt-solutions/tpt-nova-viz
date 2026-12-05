// SPDX-License-Identifier: MIT OR Apache-2.0
//! Minimal vector PDF writer: stroked lines and Helvetica text on one page.
//! Coordinates are PDF points with the origin at the bottom-left corner.

/// A stroked line segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PdfLine {
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub width: f32,
    /// RGB in `0..=1`.
    pub rgb: [f32; 3],
}

/// A line of Helvetica text, anchored at its baseline start.
#[derive(Debug, Clone, PartialEq)]
pub struct PdfText {
    pub at: [f32; 2],
    pub size: f32,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PdfPage {
    pub width: f32,
    pub height: f32,
    pub lines: Vec<PdfLine>,
    pub texts: Vec<PdfText>,
}

fn escape_pdf(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' | '(' | ')' => {
                out.push('\\');
                out.push(c);
            }
            // Helvetica with WinAnsi: keep printable ASCII and Latin-1; replace the rest.
            c if (' '..='~').contains(&c) => out.push(c),
            c if (c as u32) >= 0xA0 && (c as u32) <= 0xFF => out.push(c),
            _ => out.push('?'),
        }
    }
    out
}

fn content_stream(page: &PdfPage) -> String {
    let mut s = String::new();
    for l in &page.lines {
        s.push_str(&format!(
            "{:.3} {:.3} {:.3} RG {:.3} w {:.3} {:.3} m {:.3} {:.3} l S\n",
            l.rgb[0], l.rgb[1], l.rgb[2], l.width, l.from[0], l.from[1], l.to[0], l.to[1]
        ));
    }
    for t in &page.texts {
        s.push_str(&format!(
            "BT /F1 {:.2} Tf {:.3} {:.3} Td ({}) Tj ET\n",
            t.size,
            t.at[0],
            t.at[1],
            escape_pdf(&t.text)
        ));
    }
    s
}

/// Serialises `page` as a single-page PDF 1.4 document.
pub fn write_pdf(page: &PdfPage) -> Vec<u8> {
    let content = content_stream(page);
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.3} {:.3}] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
            page.width, page.height
        ),
        format!("<< /Length {} >>\nstream\n{}endstream", content.len(), content),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
    ];
    let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, body).as_bytes());
    }
    let xref_at = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for off in &offsets {
        out.extend_from_slice(format!("{:010} 00000 n \n", off).as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            objects.len() + 1,
            xref_at
        )
        .as_bytes(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_has_header_xref_and_escaped_text() {
        let page = PdfPage {
            width: 612.0,
            height: 792.0,
            lines: vec![PdfLine {
                from: [10.0, 10.0],
                to: [100.0, 10.0],
                width: 0.5,
                rgb: [0.0, 0.0, 0.0],
            }],
            texts: vec![PdfText {
                at: [20.0, 700.0],
                size: 12.0,
                text: "Gap (A) \\ B".into(),
            }],
        };
        let bytes = write_pdf(&page);
        let s = String::from_utf8_lossy(&bytes);
        assert!(s.starts_with("%PDF-1.4"));
        assert!(s.contains("xref"));
        assert!(s.contains("(Gap \\(A\\) \\\\ B) Tj"));
        assert!(s.trim_end().ends_with("%%EOF"));
        // The startxref offset must point at the xref keyword.
        let start = s.rfind("startxref\n").unwrap() + "startxref\n".len();
        let end = s[start..].find('\n').unwrap() + start;
        let off: usize = s[start..end].parse().unwrap();
        assert_eq!(&bytes[off..off + 4], b"xref");
    }
}
