//! Convert draw.io diagrams into Unicode box-drawing text.

pub mod layout;
pub mod parse;
pub mod render;
pub mod text;

pub use layout::{Options, Scale};
pub use parse::Error;

#[derive(Debug, Clone)]
pub enum PageSelector {
    /// 1-based page number.
    Index(usize),
    Name(String),
}

/// Render one page of a draw.io file to text.
pub fn convert(xml: &str, page: &PageSelector, options: Options) -> Result<String, Error> {
    let pages = parse::parse_pages(xml)?;
    let found = match page {
        PageSelector::Index(index) => index.checked_sub(1).and_then(|i| pages.get(i)),
        PageSelector::Name(name) => pages.iter().find(|p| &p.name == name),
    };
    let names: Vec<&str> = pages.iter().map(|p| p.name.as_str()).collect();
    let selected = found.ok_or_else(|| format!("no page {page:?}; pages are {names:?}"))?;
    Ok(render::render(&layout::layout(
        &selected.cells,
        selected.math,
        options,
    )))
}
