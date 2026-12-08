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

/// An RGB image placed on the page. Pixels are stored uncompressed (8 bits per channel), so
/// large images make large files; scale the image down before placing it.
#[derive(Debug, Clone, PartialEq)]
pub struct PdfImage {
    /// Bottom-left corner on the page, in points.
    pub at: [f32; 2],
    /// Width and height on the page, in points.
    pub size: [f32; 2],
    pub width: u32,
    pub height: u32,
    /// `width * height * 3` bytes, row-major from the top row.
    pub rgb: Vec<u8>,
}

impl PdfImage {
    /// Places an RGBA image, dropping its alpha channel. Transparent pixels come out as black.
    pub fn from_rgba(at: [f32; 2], size: [f32; 2], img: &tpt_nova_viz_core::RgbaImage) -> Self {
        let rgb = img
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        Self {
            at,
            size,
            width: img.width,
            height: img.height,
            rgb,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PdfPage {
    pub width: f32,
    pub height: f32,
    pub lines: Vec<PdfLine>,
    pub texts: Vec<PdfText>,
    pub images: Vec<PdfImage>,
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

/// The page's drawing commands. Image `i` is XObject `/Im{i+1}`.
fn content_stream(page: &PdfPage) -> String {
    let mut s = String::new();
    for l in &page.lines {
        s.push_str(&format!(
            "{:.3} {:.3} {:.3} RG {:.3} w {:.3} {:.3} m {:.3} {:.3} l S\n",
            l.rgb[0], l.rgb[1], l.rgb[2], l.width, l.from[0], l.from[1], l.to[0], l.to[1]
        ));
    }
    for (i, im) in page.images.iter().enumerate() {
        s.push_str(&format!(
            "q {:.3} 0 0 {:.3} {:.3} {:.3} cm /Im{} Do Q\n",
            im.size[0],
            im.size[1],
            im.at[0],
            im.at[1],
            i + 1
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
///
/// Objects: 1 catalog, 2 page tree, 3 page, 4 content, 5 Helvetica, then one image XObject per
/// entry in `page.images`.
pub fn write_pdf(page: &PdfPage) -> Vec<u8> {
    let content = content_stream(page);
    let mut xobjects = String::new();
    for i in 0..page.images.len() {
        xobjects.push_str(&format!("/Im{} {} 0 R ", i + 1, 6 + i));
    }
    let xobject_resource = if page.images.is_empty() {
        String::new()
    } else {
        format!(" /XObject << {xobjects}>>")
    };
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.3} {:.3}] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >>{} >> >>",
            page.width, page.height, xobject_resource
        )
        .into_bytes(),
        [
            format!("<< /Length {} >>\nstream\n", content.len()).into_bytes(),
            content.into_bytes(),
            b"endstream".to_vec(),
        ]
        .concat(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_vec(),
    ];
    for im in &page.images {
        let mut obj = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Length {} >>\nstream\n",
            im.width,
            im.height,
            im.rgb.len()
        )
        .into_bytes();
        obj.extend_from_slice(&im.rgb);
        obj.extend_from_slice(b"\nendstream");
        objects.push(obj);
    }

    let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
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
            images: Vec::new(),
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

    #[test]
    fn images_are_xobjects_with_their_pixels() {
        let mut img = tpt_nova_viz_core::RgbaImage::new(2, 1);
        img.set(0, 0, [255, 0, 0, 255]);
        img.set(1, 0, [0, 0, 255, 128]);
        let page = PdfPage {
            width: 200.0,
            height: 100.0,
            lines: Vec::new(),
            texts: Vec::new(),
            images: vec![PdfImage::from_rgba([10.0, 10.0], [40.0, 20.0], &img)],
        };
        let bytes = write_pdf(&page);
        let s = String::from_utf8_lossy(&bytes);
        assert!(s.contains("/XObject << /Im1 6 0 R >>"));
        assert!(s.contains("/Subtype /Image /Width 2 /Height 1 /ColorSpace /DeviceRGB"));
        assert!(s.contains("q 40.000 0 0 20.000 10.000 10.000 cm /Im1 Do Q"));
        // Six RGB bytes of pixel data follow the image dictionary.
        assert!(bytes.windows(6).any(|w| w == [255, 0, 0, 0, 0, 255]));
        let start = s.rfind("startxref\n").unwrap() + "startxref\n".len();
        let end = s[start..].find('\n').unwrap() + start;
        let off: usize = s[start..end].parse().unwrap();
        assert_eq!(&bytes[off..off + 4], b"xref");
    }
}
