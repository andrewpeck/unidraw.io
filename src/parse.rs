//! Reading draw.io files: pages, (de)compression, cells and styles.

use std::collections::HashMap;
use std::io::Read;

use base64::Engine;
use flate2::read::DeflateDecoder;
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

pub type Error = Box<dyn std::error::Error>;

pub type Point = (f64, f64);

#[derive(Debug, Clone, Default)]
pub struct Geometry {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub relative: bool,
    pub source_point: Option<Point>,
    pub target_point: Option<Point>,
    pub points: Vec<Point>,
    /// Absolute pixel shift of a label (`<mxPoint as="offset">`).
    pub offset: Option<Point>,
}

#[derive(Debug, Clone, Default)]
pub struct Cell {
    pub id: String,
    pub parent: Option<String>,
    pub value: String,
    pub style: Style,
    pub vertex: bool,
    pub edge: bool,
    pub visible: bool,
    pub source: Option<String>,
    pub target: Option<String>,
    pub geometry: Option<Geometry>,
}

/// A parsed `key=value;key2=value2;bareword` style string.
#[derive(Debug, Clone, Default)]
pub struct Style(HashMap<String, String>);

impl Style {
    pub fn parse(text: &str) -> Style {
        Style(
            text.split(';')
                .filter(|token| !token.is_empty())
                .map(|token| match token.split_once('=') {
                    Some((key, value)) => (key.to_string(), value.to_string()),
                    None => (token.to_string(), String::new()),
                })
                .collect(),
        )
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    pub fn flag(&self, key: &str) -> bool {
        self.get(key) == Some("1")
    }

    pub fn num(&self, key: &str) -> Option<f64> {
        self.get(key)?.parse().ok()
    }

    /// True for both `shape=name` and a bare leading `name;` token.
    pub fn is_shape(&self, name: &str) -> bool {
        self.get("shape") == Some(name) || self.0.contains_key(name)
    }
}

#[derive(Debug, Clone)]
pub struct Page {
    pub name: String,
    pub cells: Vec<Cell>,
    /// The model has `math="1"`, so labels may contain LaTeX/AsciiMath.
    pub math: bool,
}

/// Parse either an `<mxfile>` (one page per `<diagram>`) or a bare `<mxGraphModel>`.
pub fn parse_pages(xml: &str) -> Result<Vec<Page>, Error> {
    let mut reader = Reader::from_str(xml);
    let mut pages = Vec::new();
    loop {
        match reader.read_event()? {
            Event::Start(e) if e.name().as_ref() == "diagram" => {
                let name = attr(&e, "name")?.unwrap_or_default();
                let inner = reader.read_text(e.name())?.into_inner();
                let model = match inner.trim() {
                    "" => String::new(),
                    text if text.starts_with('<') => inner.into_owned(),
                    text => decompress(text)?,
                };
                pages.push(page(name, &model)?);
            }
            Event::Start(e) if e.name().as_ref() == "mxGraphModel" => {
                return Ok(vec![page(String::new(), xml)?]);
            }
            Event::Eof => return Ok(pages),
            _ => {}
        }
    }
}

fn page(name: String, model: &str) -> Result<Page, Error> {
    Ok(Page {
        name,
        cells: parse_cells(model)?,
        math: model_math(model)?,
    })
}

/// Whether the first `<mxGraphModel>` enables math typesetting.
fn model_math(xml: &str) -> Result<bool, Error> {
    let mut reader = Reader::from_str(xml);
    loop {
        match reader.read_event()? {
            Event::Start(e) | Event::Empty(e) if e.name().as_ref() == "mxGraphModel" => {
                return Ok(attr(&e, "math")?.as_deref() == Some("1"));
            }
            Event::Eof => return Ok(false),
            _ => {}
        }
    }
}

/// Decode a compressed `<diagram>` payload: base64 -> raw deflate -> URI-encoded XML.
pub fn decompress(data: &str) -> Result<String, Error> {
    let compact: String = data.split_whitespace().collect();
    let bytes = base64::engine::general_purpose::STANDARD.decode(compact)?;
    let mut inflated = String::new();
    DeflateDecoder::new(bytes.as_slice()).read_to_string(&mut inflated)?;
    Ok(percent_encoding::percent_decode_str(&inflated)
        .decode_utf8()?
        .into_owned())
}

/// Collect every `mxCell` in a model, including those wrapped in `<UserObject>`/`<object>`.
pub fn parse_cells(xml: &str) -> Result<Vec<Cell>, Error> {
    let mut reader = Reader::from_str(xml);
    let mut cells = Vec::new();
    let mut current: Option<Cell> = None;
    let mut wrapper: Option<(Option<String>, Option<String>)> = None;
    let mut in_points = false;
    loop {
        let event = reader.read_event()?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(e) | Event::Empty(e) => match e.name().as_ref() {
                "UserObject" | "object" if !empty => {
                    wrapper = Some((attr(&e, "id")?, attr(&e, "label")?));
                }
                "mxCell" => {
                    let cell = new_cell(&e, wrapper.as_ref())?;
                    if empty {
                        cells.push(cell);
                    } else {
                        current = Some(cell);
                    }
                }
                "mxGeometry" => {
                    if let Some(cell) = current.as_mut() {
                        cell.geometry = Some(new_geometry(&e)?);
                    }
                }
                "Array" => in_points = !empty && attr(&e, "as")?.as_deref() == Some("points"),
                "mxPoint" => {
                    if let Some(geometry) = current.as_mut().and_then(|c| c.geometry.as_mut()) {
                        let point = (num_attr(&e, "x")?, num_attr(&e, "y")?);
                        match (in_points, attr(&e, "as")?.as_deref()) {
                            (true, _) => geometry.points.push(point),
                            (false, Some("sourcePoint")) => geometry.source_point = Some(point),
                            (false, Some("targetPoint")) => geometry.target_point = Some(point),
                            (false, Some("offset")) => geometry.offset = Some(point),
                            _ => {}
                        }
                    }
                }
                _ => {}
            },
            Event::End(e) => match e.name().as_ref() {
                "mxCell" => cells.extend(current.take()),
                "Array" => in_points = false,
                "UserObject" | "object" => wrapper = None,
                _ => {}
            },
            Event::Eof => return Ok(cells),
            _ => {}
        }
    }
}

fn new_cell(
    e: &BytesStart,
    _wrapper: Option<&(Option<String>, Option<String>)>,
) -> Result<Cell, Error> {
    let (wrapper_id, wrapper_label) = _wrapper.cloned().unwrap_or_default();
    Ok(Cell {
        id: attr(e, "id")?.or(wrapper_id).unwrap_or_default(),
        parent: attr(e, "parent")?,
        value: attr(e, "value")?.or(wrapper_label).unwrap_or_default(),
        style: Style::parse(&attr(e, "style")?.unwrap_or_default()),
        vertex: attr(e, "vertex")?.as_deref() == Some("1"),
        edge: attr(e, "edge")?.as_deref() == Some("1"),
        visible: attr(e, "visible")?.as_deref() != Some("0"),
        source: attr(e, "source")?,
        target: attr(e, "target")?,
        geometry: None,
    })
}

fn new_geometry(e: &BytesStart) -> Result<Geometry, Error> {
    Ok(Geometry {
        x: num_attr(e, "x")?,
        y: num_attr(e, "y")?,
        width: num_attr(e, "width")?,
        height: num_attr(e, "height")?,
        relative: attr(e, "relative")?.as_deref() == Some("1"),
        ..Geometry::default()
    })
}

fn attr(e: &BytesStart, key: &str) -> Result<Option<String>, Error> {
    match e.try_get_attribute(key)? {
        Some(a) => Ok(Some(
            a.normalized_value(XmlVersion::Implicit1_0)?.into_owned(),
        )),
        None => Ok(None),
    }
}

fn num_attr(e: &BytesStart, key: &str) -> Result<f64, Error> {
    Ok(attr(e, key)?.and_then(|v| v.parse().ok()).unwrap_or(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::DeflateEncoder};
    use std::io::Write;

    fn compress(xml: &str) -> String {
        let encoded: String =
            percent_encoding::utf8_percent_encode(xml, percent_encoding::NON_ALPHANUMERIC)
                .collect();
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(encoded.as_bytes()).unwrap();
        base64::engine::general_purpose::STANDARD.encode(encoder.finish().unwrap())
    }

    const MODEL: &str = r#"<mxGraphModel math="1"><root>
        <mxCell id="0"/><mxCell id="1" parent="0"/>
        <mxCell id="a" value="A &amp;amp; B" style="rounded=1;whiteSpace=wrap;" vertex="1" parent="1">
          <mxGeometry x="10" y="20" width="120" height="60" as="geometry"/>
        </mxCell>
        <UserObject label="Wrapped" id="u"><mxCell style="text;" vertex="1" parent="1">
          <mxGeometry x="0" y="0" width="40" height="20" as="geometry"/></mxCell></UserObject>
        <mxCell id="e" edge="1" source="a" parent="1" style="endArrow=none;">
          <mxGeometry relative="1" as="geometry">
            <mxPoint x="5" y="6" as="targetPoint"/>
            <mxPoint x="7" y="8" as="offset"/>
            <Array as="points"><mxPoint x="1" y="2"/><mxPoint x="3" y="4"/></Array>
          </mxGeometry>
        </mxCell>
    </root></mxGraphModel>"#;

    fn check(cells: &[Cell]) {
        assert_eq!(cells.len(), 5);
        let a = &cells[2];
        assert_eq!(a.value, "A &amp; B");
        assert!(a.vertex && a.style.flag("rounded"));
        assert_eq!(a.geometry.as_ref().unwrap().width, 120.0);
        assert_eq!(
            (cells[3].id.as_str(), cells[3].value.as_str()),
            ("u", "Wrapped")
        );
        assert!(cells[3].style.is_shape("text"));
        let e = cells[4].geometry.as_ref().unwrap();
        assert_eq!(e.points, vec![(1.0, 2.0), (3.0, 4.0)]);
        assert_eq!(e.target_point, Some((5.0, 6.0)));
        assert_eq!(e.source_point, None);
        assert_eq!(e.offset, Some((7.0, 8.0)));
    }

    #[test]
    fn bare_model() {
        let pages = parse_pages(MODEL).unwrap();
        check(&pages[0].cells);
    }

    #[test]
    fn uncompressed_and_compressed_pages() {
        let file = format!(
            r#"<mxfile><diagram name="One">{MODEL}</diagram><diagram name="Two">{}</diagram></mxfile>"#,
            compress(MODEL)
        );
        let pages = parse_pages(&file).unwrap();
        assert_eq!(pages.len(), 2);
        assert_eq!(
            (pages[0].name.as_str(), pages[1].name.as_str()),
            ("One", "Two")
        );
        check(&pages[0].cells);
        check(&pages[1].cells);
        assert!(pages[0].math && pages[1].math);
    }

    #[test]
    fn style_parsing() {
        let style = Style::parse("ellipse;strokeWidth=2;dashed=1;");
        assert!(style.is_shape("ellipse"));
        assert!(style.flag("dashed"));
        assert_eq!(style.num("strokeWidth"), Some(2.0));
        assert!(Style::parse("shape=swimlane").is_shape("swimlane"));
    }

    #[test]
    fn object_wrappers_and_bare_cells() {
        let model = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
            <object label="Obj" id="o"><mxCell style="text;" vertex="1" parent="1"><mxGeometry width="10" height="10" as="geometry"/></mxCell></object>
            <UserObject label="lonely" id="empty"/>
            <mxCell id="after" value="After" vertex="1" parent="1"><mxGeometry width="10" height="10" as="geometry"/></mxCell>
        </root></mxGraphModel>"#;
        let cells = parse_cells(model).unwrap();
        let named: Vec<(&str, &str)> = cells
            .iter()
            .map(|c| (c.id.as_str(), c.value.as_str()))
            .collect();
        // An empty <UserObject/> has no cell, and its label doesn't leak to the next one.
        assert_eq!(
            named,
            vec![("0", ""), ("1", ""), ("o", "Obj"), ("after", "After")]
        );
    }

    #[test]
    fn empty_and_named_pages() {
        let file = r#"<mxfile><diagram name="Blank" id="a"></diagram><diagram name="Two words" id="b"><mxGraphModel><root><mxCell id="0"/></root></mxGraphModel></diagram></mxfile>"#;
        let pages = parse_pages(file).unwrap();
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].name, "Blank");
        assert!(pages[0].cells.is_empty());
        assert_eq!(pages[1].name, "Two words");
        assert_eq!(pages[1].cells.len(), 1);
        assert!(!pages[1].math);
    }

    #[test]
    fn compressed_payload_with_line_breaks() {
        let data = compress(MODEL);
        let wrapped: String = data
            .as_bytes()
            .chunks(40)
            .map(|chunk| std::str::from_utf8(chunk).unwrap())
            .collect::<Vec<_>>()
            .join("\n  ");
        assert_eq!(decompress(&wrapped).unwrap(), MODEL);
    }

    #[test]
    fn corrupt_payload_is_an_error() {
        assert!(decompress("not base64 !!").is_err());
        let file = r#"<mxfile><diagram name="x">@@@@</diagram></mxfile>"#;
        assert!(parse_pages(file).is_err());
    }

    #[test]
    fn hidden_cells_and_geometry_defaults() {
        let model = r#"<mxGraphModel><root>
            <mxCell id="h" vertex="1" visible="0"><mxGeometry x="5" as="geometry"/></mxCell>
        </root></mxGraphModel>"#;
        let cells = parse_cells(model).unwrap();
        assert!(!cells[0].visible);
        let g = cells[0].geometry.as_ref().unwrap();
        assert_eq!((g.x, g.y, g.width, g.height), (5.0, 0.0, 0.0, 0.0));
        assert!(!g.relative && g.offset.is_none());
    }

    #[test]
    fn style_edge_cases() {
        let style = Style::parse(";;text;;fontSize=8;rotation=-90;image=data:image/png,AAA=;");
        assert!(style.is_shape("text"));
        assert_eq!(style.num("fontSize"), Some(8.0));
        assert_eq!(style.num("rotation"), Some(-90.0));
        assert_eq!(style.get("image"), Some("data:image/png,AAA="));
        assert_eq!(style.num("missing"), None);
        assert!(!style.flag("text"));
    }
}
