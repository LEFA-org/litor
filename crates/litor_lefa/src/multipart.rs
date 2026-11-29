//! `multipart/form-data`, written by hand (RFC 7578): a boundary, and parts
//! that are either text fields or files. Enough for the three upload routes,
//! and the whole body is built in memory, which their size limits allow.

/// A form being built.
#[derive(Debug, Clone)]
pub struct Multipart {
    parts: Vec<Part>,
}

#[derive(Debug, Clone)]
struct Part {
    name: String,
    file: Option<(String, String)>,
    body: Vec<u8>,
}

impl Default for Multipart {
    fn default() -> Self {
        Self::new()
    }
}

impl Multipart {
    pub fn new() -> Self {
        Self { parts: Vec::new() }
    }

    /// A plain field.
    pub fn text(mut self, name: &str, value: &str) -> Self {
        self.parts.push(Part { name: name.to_owned(), file: None, body: value.as_bytes().to_vec() });
        self
    }

    /// A file field: its name as the server will see it, and its type.
    pub fn file(mut self, name: &str, file_name: &str, content_type: &str, bytes: &[u8]) -> Self {
        self.parts.push(Part {
            name: name.to_owned(),
            file: Some((file_name.to_owned(), content_type.to_owned())),
            body: bytes.to_vec(),
        });
        self
    }

    /// The body, and the `Content-Type` header that goes with it.
    ///
    /// The boundary is random, and drawn again in the vanishing case that a
    /// part happens to contain it.
    pub fn finish(self) -> (String, Vec<u8>) {
        let boundary = loop {
            let b = format!("----litor-{}", crate::util::random_hex(16));
            let needle = b.as_bytes();
            if !self.parts.iter().any(|p| contains(&p.body, needle)) {
                break b;
            }
        };
        let body = self.encode(&boundary);
        (format!("multipart/form-data; boundary={boundary}"), body)
    }

    fn encode(&self, boundary: &str) -> Vec<u8> {
        let size: usize = self.parts.iter().map(|p| p.body.len() + 200).sum();
        let mut out = Vec::with_capacity(size + 64);
        for p in &self.parts {
            out.extend_from_slice(b"--");
            out.extend_from_slice(boundary.as_bytes());
            out.extend_from_slice(b"\r\n");
            out.extend_from_slice(b"Content-Disposition: form-data; name=\"");
            out.extend_from_slice(quote(&p.name).as_bytes());
            out.push(b'"');
            if let Some((file_name, content_type)) = &p.file {
                out.extend_from_slice(b"; filename=\"");
                out.extend_from_slice(quote(file_name).as_bytes());
                out.extend_from_slice(b"\"\r\nContent-Type: ");
                out.extend_from_slice(content_type.as_bytes());
            }
            out.extend_from_slice(b"\r\n\r\n");
            out.extend_from_slice(&p.body);
            out.extend_from_slice(b"\r\n");
        }
        out.extend_from_slice(b"--");
        out.extend_from_slice(boundary.as_bytes());
        out.extend_from_slice(b"--\r\n");
        out
    }
}

/// A name inside the header's quotes. RFC 7578 §4.2 leaves the escaping to
/// the HTML standard, which percent-encodes `"`, CR and LF; a file name is
/// UTF-8 as it is.
fn quote(s: &str) -> String {
    s.replace('"', "%22").replace('\r', "%0D").replace('\n', "%0A")
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_is_laid_out_as_the_rfc_says() {
        let form = Multipart::new().text("label", "Wheels on").file("file", "car.litor", "application/json", b"{}");
        let body = form.encode("XYZ");
        let text = String::from_utf8(body).unwrap();
        assert_eq!(
            text,
            "--XYZ\r\nContent-Disposition: form-data; name=\"label\"\r\n\r\nWheels on\r\n\
             --XYZ\r\nContent-Disposition: form-data; name=\"file\"; filename=\"car.litor\"\r\nContent-Type: application/json\r\n\r\n{}\r\n\
             --XYZ--\r\n"
        );
    }

    #[test]
    fn the_boundary_is_in_the_header_and_not_in_a_part() {
        let (ct, body) = Multipart::new().text("a", "b").finish();
        let boundary = ct.strip_prefix("multipart/form-data; boundary=").unwrap();
        assert!(boundary.len() > 20);
        assert!(body.starts_with(format!("--{boundary}\r\n").as_bytes()));
        assert!(body.ends_with(format!("--{boundary}--\r\n").as_bytes()));
    }

    #[test]
    fn a_quote_in_a_file_name_cannot_end_the_header() {
        let text = String::from_utf8(Multipart::new().file("file", "a\"b.png", "image/png", b"").encode("B")).unwrap();
        assert!(text.contains("filename=\"a%22b.png\""), "{text}");
    }
}
