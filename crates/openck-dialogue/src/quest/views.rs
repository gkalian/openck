//! `Data\DialogueViews\<view FormID>.xml` files: the Dialogue View window layout.
//!
//! This is a serialization of a MindFusion FlowChart diagram (`flowchartx64.dll`). We need node rectangles, table rows
//! and links. The file is kept whole as is: an edit replaces only the needed piece, the other bytes do not change.

use openck_lang::pick;
use std::ops::Range;

use crate::quest::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    /// A branch frame (`std:ShapeNode`).
    Branch,
    /// A topic with responses (`std:TableNode`).
    Topic,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: u32,
    pub kind: NodeKind,
    /// Top-left corner and size.
    pub bounds: [f32; 4],
    /// Branch or topic name.
    pub title: String,
    /// FormID from the start of the tooltip.
    pub form: Option<u32>,
    /// The topic's responses: FormID and text.
    pub rows: Vec<(Option<u32>, String)>,
    /// The heights of the caption and of the rows of a topic.
    pub caption: f32,
    pub heights: Vec<f32>,
    bounds_at: Range<usize>,
    /// The whole element.
    whole: Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub from: u32,
    pub to: u32,
    /// Source table row (−1 means the node itself).
    pub from_row: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct View {
    data: Vec<u8>,
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
    /// The elements of the links in the same order.
    links_at: Vec<Range<usize>>,
}

/// A topic to be put into a view.
#[derive(Clone, Debug)]
pub struct NewTopic<'a> {
    /// FormIDs as in the plugin of the view.
    pub form: u32,
    /// `EditorID: prompt`; the prompt is bold in the CK.
    pub name: &'a str,
    pub prompt: &'a str,
    pub rows: &'a [(u32, String)],
    pub at: [f32; 2],
    pub width: f32,
}

/// What a branch is: its frame is coloured by it (by `DLBR DNAM` of 2 700 frames of Skyrim.esm).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchKind {
    TopLevel,
    Blocking,
    Normal,
}

impl BranchKind {
    pub fn of(flags: u32) -> BranchKind {
        match flags {
            f if f & 1 != 0 => BranchKind::TopLevel,
            f if f & 2 != 0 => BranchKind::Blocking,
            _ => BranchKind::Normal,
        }
    }

    fn color(self) -> &'static str {
        match self {
            BranchKind::TopLevel => "#FFF0CC60",
            BranchKind::Blocking => "#FFCCF0CC",
            BranchKind::Normal => "#FFCCCCF0",
        }
    }
}

/// How far the frame of a branch goes beyond its topics.
pub const FRAME: f32 = 25.0;
/// The column of a table with FormIDs.
const IDS: f32 = 50.0;

/// The height of a row or a caption with a text in a column of this width: 16 for a line and 12 round them.
pub fn height(text: &str, width: f32) -> f32 {
    let line = (width * 0.15).max(8.0);
    12.0 + 16.0 * (text.chars().count() as f32 / line).ceil().clamp(1.0, 12.0)
}

/// The size of a topic with its texts.
pub fn topic_size(name: &str, prompt: &str, rows: &[(u32, String)], width: f32) -> (f32, Vec<f32>) {
    (height(&format!("{name}: {prompt}"), width), rows.iter().map(|r| height(&r.1, width - IDS)).collect())
}

/// The height of the whole table. In the CK a topic without infos is 130 high; one as high as its caption shows no name.
pub fn topic_height(caption: f32, heights: &[f32]) -> f32 {
    if heights.is_empty() { caption.max(130.0) } else { caption + heights.iter().sum::<f32>() }
}

/// Path of the view file in Data. The number is as in the plugin where the view was created.
pub fn path(form: u32) -> String {
    format!("DialogueViews\\{form:08X}.xml")
}

/// The contents of the first `<tag …>…</tag>` in `s[at]`: the bounds of the contents.
fn inner(s: &str, at: Range<usize>, tag: &str) -> Option<Range<usize>> {
    let hay = &s[at.clone()];
    let open = format!("<{tag}");
    let mut from = 0;
    loop {
        let i = from + hay[from..].find(&open)?;
        let after = &hay[i + open.len()..];
        if after.starts_with(['>', ' ', '/']) {
            let end = i + hay[i..].find('>')? + 1;
            if hay[..end].ends_with("/>") {
                return Some(at.start + end..at.start + end);
            }
            let close = end + hay[end..].find(&format!("</{tag}>"))?;
            return Some(at.start + end..at.start + close);
        }
        from = i + open.len();
    }
}

/// Consecutive `<tag …>…</tag>` elements inside `at`: (opening tag, contents). There are no nested tags of the same
/// name.
fn each(s: &str, at: Range<usize>, tag: &str) -> Vec<(Range<usize>, Range<usize>)> {
    let (open, close) = (format!("<{tag} "), format!("</{tag}>"));
    let mut out = Vec::new();
    let mut p = at.start;
    while let Some(i) = s[p..at.end].find(&open) {
        let start = p + i;
        let Some(head) = s[start..at.end].find('>') else { break };
        let body = start + head + 1;
        let Some(e) = s[body..at.end].find(&close) else { break };
        out.push((start..body, body..body + e));
        p = body + e + close.len();
    }
    out
}

fn attr<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    let i = head.find(&format!(" {name}=\""))? + name.len() + 3;
    let e = head[i..].find('"')?;
    Some(&head[i..i + e])
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn form(s: &str) -> Option<u32> {
    u32::from_str_radix(s.get(..8)?, 16).ok()
}

fn bounds(s: &str) -> Option<[f32; 4]> {
    let mut v = s.split(',').map(|x| x.trim().parse::<f32>());
    let mut out = [0.0; 4];
    for o in &mut out {
        *o = v.next()?.ok()?;
    }
    v.next().is_none().then_some(out)
}

/// A new view's file, as the CK writes it on OK in the view window while it is empty and has not been scrolled (11
/// Skyrim.esm files match byte for byte, for example `000009FA.xml`). The CK writes it through MindFusion into
/// `Data\DialogueViews\`, creating the folder, and makes the file read-only (we do not: that is for Perforce). When the
/// view form is deleted, the CK deletes the file too.
pub const EMPTY: &[u8] = include_bytes!("view_empty.xml");

impl Default for View {
    fn default() -> Self {
        View::new()
    }
}

impl View {
    /// A new empty view ([`EMPTY`]).
    pub fn new() -> View {
        View::parse(EMPTY).expect("файл пустого вида разбирается")
    }

    /// Parse a file. Text that is not UTF-8 is read as Latin-1: offsets and bytes do not change.
    pub fn parse(data: &[u8]) -> Result<View> {
        // Character by character: a Latin-1 copy has different offsets, so non-ASCII bytes are replaced with `?` one to
        // one.
        let ascii: String;
        let s = match std::str::from_utf8(data) {
            Ok(s) => s,
            Err(_) => {
                ascii = data.iter().map(|b| if b.is_ascii() { *b as char } else { '?' }).collect();
                &ascii
            }
        };
        // The closing tag is not looked for: in the Dawnguard file (020142A6.xml) the CK did not write the last
        // character.
        let start = s.find("<Diagram").ok_or(Error::View(pick("no Diagram element", "нет элемента Diagram")))?;
        let root = start..s.len();
        let nodes_at = inner(s, root.clone(), "Nodes").ok_or(Error::View(pick("no Nodes element", "нет элемента Nodes")))?;
        let links_at = inner(s, nodes_at.end..root.end, "Links").ok_or(Error::View(pick("no Links element",
            "нет элемента Links")))?;
        let mut nodes = Vec::new();
        for (head, body) in each(s, nodes_at, "Node") {
            let whole = head.start..body.end + "</Node>".len();
            let head = &s[head];
            let text = |tag: &str| inner(s, body.clone(), tag).map(|r| unescape(&s[r])).unwrap_or_default();
            let kind = match attr(head, "Class") {
                Some("std:ShapeNode") => NodeKind::Branch,
                Some("std:TableNode") => NodeKind::Topic,
                _ => NodeKind::Other,
            };
            let bounds_at = inner(s, body.clone(), "Bounds").ok_or(Error::View(pick("a node without Bounds",
                "узел без Bounds")))?;
            let mut rows = Vec::new();
            if let Some(cells) = inner(s, body.clone(), "Cells") {
                let texts: Vec<String> = cell_texts(s, cells);
                for pair in texts.chunks(2) {
                    rows.push((form(&pair[0]), pair.get(1).cloned().unwrap_or_default()));
                }
            }
            nodes.push(Node {
                id: attr(head, "Id").and_then(|x| x.parse().ok()).ok_or(Error::View(pick("a node without Id",
                    "узел без Id")))?,
                kind,
                bounds: bounds(&s[bounds_at.clone()]).ok_or(Error::View(pick("Bounds is not four numbers",
                    "Bounds — не четыре числа")))?,
                title: text(if kind == NodeKind::Topic { "Caption" } else { "Text" }),
                form: form(&text("ToolTip")),
                rows,
                caption: text("CaptionHeight").parse().unwrap_or(0.0),
                heights: inner(s, body.clone(), "Rows").map_or(Vec::new(), |r| row_heights(s, r)),
                bounds_at,
                whole,
            });
        }
        let (mut links, mut places) = (Vec::new(), Vec::new());
        for (head, body) in each(s, links_at, "Link") {
            let end = |tag: &str| -> Option<u32> {
                let i = body.start + s[body.clone()].find(&format!("<{tag} "))?;
                attr(&s[i..i + s[i..].find('>')?], "Id")?.parse().ok()
            };
            let row = inner(s, body.clone(), "OriginRow").and_then(|r| s[r].trim().parse().ok());
            if let (Some(from), Some(to)) = (end("Origin"), end("Destination")) {
                links.push(Link {
                    from,
                    to,
                    from_row: row.unwrap_or(-1),
                });
                places.push(head.start..body.end + "</Link>".len());
            }
        }
        Ok(View {
            data: data.to_vec(),
            nodes,
            links,
            links_at: places,
        })
    }

    pub fn to_bytes(&self) -> &[u8] {
        &self.data
    }

    /// Move a node (the size stays). Link polylines are not recomputed: the CK rebuilds them itself ⚠. Returns
    /// `false` if there is no such node.
    pub fn move_node(&mut self, id: u32, x: f32, y: f32) -> Result<bool> {
        let Some(n) = self.nodes.iter().find(|n| n.id == id) else {
            return Ok(false);
        };
        if !x.is_finite() || !y.is_finite() {
            return Err(Error::View(pick("coordinates are not numbers", "координаты — не числа")));
        }
        let new = format!("{x:.6}, {y:.6}, {:.6}, {:.6}", n.bounds[2], n.bounds[3]);
        let mut data = self.data.clone();
        data.splice(n.bounds_at.clone(), new.into_bytes());
        *self = View::parse(&data)?;
        Ok(true)
    }

    /// Change the FormIDs in the hints and in the first column of the tables.
    pub fn map_forms(&mut self, f: impl Fn(u32) -> u32) -> Result<()> {
        let s = self.text()?;
        let mut edits = Vec::new();
        let mut take = |at: Range<usize>| {
            let at = at.start..at.end.min(at.start + 8);
            if at.len() == 8 && let Some(Ok(x)) = s.get(at.clone()).map(|t| u32::from_str_radix(t, 16)) {
                edits.push((at, format!("{:08X}", f(x))));
            }
        };
        for n in &self.nodes {
            if let Some(at) = inner(s, n.whole.clone(), "ToolTip") {
                take(at);
            }
            let Some(cells) = inner(s, n.whole.clone(), "Cells") else { continue };
            let (mut p, mut k) = (cells.start, 0);
            while let Some(at) = inner(s, p..cells.end, "Text") {
                p = at.end;
                if k % 2 == 0 {
                    take(at);
                }
                k += 1;
            }
        }
        self.splice(edits)
    }

    fn node(&self, id: u32) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Replace pieces of the file; they do not overlap.
    fn splice(&mut self, mut edits: Vec<(Range<usize>, String)>) -> Result<()> {
        edits.sort_by_key(|e| std::cmp::Reverse(e.0.start));
        let mut data = self.data.clone();
        for (at, new) in edits {
            data.splice(at, new.into_bytes());
        }
        *self = View::parse(&data)?;
        Ok(())
    }

    fn text(&self) -> Result<&str> {
        std::str::from_utf8(&self.data).map_err(|_| Error::View(pick("the view file is not in UTF-8: it cannot be edited",
            "файл вида не в UTF-8 — правка невозможна")))
    }

    fn next_id(&self) -> Result<u32> {
        let s = self.text()?;
        let ids = ["<Node ", "<Link "].into_iter().flat_map(|tag| s.match_indices(tag)).filter_map(|(i, _)| attr(&s[i..i + s[i..].find('>')?], "Id")?.parse::<u32>().ok());
        Ok(ids.max().map_or(0, |x| x + 1))
    }

    /// Put an element at the end of `<Nodes>` or `<Links>`.
    fn append(&mut self, list: &str, element: &str) -> Result<()> {
        let s = self.text()?;
        let (empty, close) = (format!("<{list}/>"), format!("</{list}>"));
        let (at, new) = match s.find(&empty) {
            Some(i) => (i..i + empty.len(), format!("<{list}>{element}{close}")),
            None => {
                let i = s.find(&close).ok_or(Error::View(pick("the list has no end", "нет конца списка")))?;
                (i..i, element.to_string())
            }
        };
        self.splice(vec![(at, new)])
    }

    /// The number of a brush of this colour; a new one if there is none.
    fn brush(&mut self, color: &str) -> Result<u32> {
        let s = self.text()?;
        let at = s.rfind("</Brushes>").ok_or(Error::View(pick("no brushes", "нет кистей")))?;
        let from = s[..at].rfind("<Brushes>").ok_or(Error::View(pick("no brushes", "нет кистей")))?;
        let mut free = 0;
        for (i, _) in s[from..at].match_indices("<Brush ") {
            let e = &s[from + i..at];
            let Some(n) = attr(&e[..e.find('>').unwrap_or(0)], "Index").and_then(|x| x.parse::<u32>().ok()) else { continue };
            free = free.max(n + 1);
            let e = &e[..e.find("</Brush>").unwrap_or(e.len())];
            if e.contains("Type=\"Solid\"") && e.contains(&format!("<Color>{color}</Color>")) {
                return Ok(n);
            }
        }
        self.splice(vec![(at..at, format!("<Brush Index=\"{free}\" Type=\"Solid\"><Color>{color}</Color></Brush>"))])?;
        Ok(free)
    }

    /// The frame of a branch; [`View::fit`] gives it the size.
    pub fn add_branch(&mut self, form: u32, name: &str, kind: BranchKind, at: [f32; 4]) -> Result<u32> {
        let (brush, id) = (self.brush(kind.color())?, self.next_id()?);
        let node = BRANCH.replace("{ID}", &id.to_string()).replace("{BOUNDS}", &four(at)).replace("{FORM}", &format!("{form:08X}")).replace("{BRUSH}", &brush.to_string());
        self.append("Nodes", &node.replace("{NAME}", &escape(name)))?;
        Ok(id)
    }

    /// The table of a topic, as the CK writes it.
    pub fn add_topic(&mut self, t: &NewTopic<'_>) -> Result<u32> {
        let (gray, white, id) = (self.brush("#FFDCDCDC")?, self.brush("#FFFFFFFF")?, self.next_id()?);
        let (caption, heights) = topic_size(t.name, t.prompt, t.rows, t.width);
        let (mut cells, mut rows) = (String::new(), String::new());
        for ((form, text), h) in t.rows.iter().zip(&heights) {
            for (text, format, align) in [(format!("{form:08X}"), 36, 1), (escape(text), 16, 0)] {
                cells += &format!("<Cell><Text>{text}</Text><ToolTip></ToolTip><TextFormat XValue=\"{format}\"><Alignment>0</Alignment><LineAlignment>{align}</LineAlignment></TextFormat><TextColor>#FF000000</TextColor><Brush Id=\"{white}\"/><ImageAlign>4</ImageAlign><ColumnSpan>1</ColumnSpan><RowSpan>1</RowSpan></Cell>");
            }
            rows += &format!("<Row><AnchorPattern Id=\"TableOutPattern\"/><Height>{h:.6}</Height><Header>False</Header><Expanded>True</Expanded></Row>");
        }
        let bold = if t.prompt.is_empty() { String::new() } else { format!(": <b>{}</b>", t.prompt) };
        let high = topic_height(caption, &heights);
        let node = TOPIC
            .replace("{ID}", &id.to_string())
            .replace("{BOUNDS}", &four([t.at[0], t.at[1], t.width, high]))
            .replace("{FORM}", &format!("{:08X}", t.form))
            .replace("{GRAY}", &gray.to_string())
            .replace("{IDS}", &format!("{IDS:.6}"))
            .replace("{REST}", &format!("{:.6}", t.width - IDS))
            .replace("{HIGH}", &format!("{caption:.6}"))
            .replace("{ROWS}", &rows)
            .replace("{CELLS}", &cells)
            .replace("{NAME}", &escape(&format!("{}{bold}", t.name)));
        self.append("Nodes", &node)?;
        Ok(id)
    }

    /// Where a link goes: from the right side of a row to the left side of the topic.
    fn way(&self, from: u32, row: i32, to: u32) -> Option<[[f32; 2]; 4]> {
        let (a, z) = (self.node(from)?, self.node(to)?);
        let y = match usize::try_from(row).ok().filter(|r| *r < a.heights.len()) {
            Some(r) => a.bounds[1] + a.caption + a.heights[..r].iter().sum::<f32>() + a.heights[r] / 2.0,
            None => a.bounds[1] + a.bounds[3] / 2.0,
        };
        let (x, end) = (a.bounds[0] + a.bounds[2], [z.bounds[0], z.bounds[1] + z.bounds[3] / 2.0]);
        let middle = (x + end[0]) / 2.0;
        Some([[x, y], [middle, y], [middle, end[1]], end])
    }

    pub fn add_link(&mut self, from: u32, row: i32, to: u32) -> Result<()> {
        let Some(way) = self.way(from, row, to) else { return Err(Error::View(pick("the node of the link is missing",
            "нет узла связи"))) };
        let (white, id) = (self.brush("#FFFFFFFF")?, self.next_id()?);
        let link = LINK
            .replace("{ID}", &id.to_string())
            .replace("{BOUNDS}", &four(around(&way)))
            .replace("{BRUSH}", &white.to_string())
            .replace("{FROM}", &from.to_string())
            .replace("{TO}", &to.to_string())
            .replace("{ROW}", &row.to_string());
        self.append("Links", &link.replace("{POINTS}", &points(&way)))
    }

    /// Take a node out with its links.
    pub fn remove(&mut self, id: u32) -> Result<()> {
        let Some(n) = self.node(id) else { return Ok(()) };
        let mut edits = vec![(n.whole.clone(), String::new())];
        edits.extend(self.links.iter().zip(&self.links_at).filter(|(l, _)| l.from == id || l.to == id).map(|(_, at)| (at.clone(), String::new())));
        self.splice(edits)
    }

    /// The topics inside a frame, by their middles.
    pub fn inside(&self, frame: u32) -> Vec<u32> {
        let Some(f) = self.node(frame) else { return Vec::new() };
        let [x, y, w, h] = f.bounds;
        let within = |b: [f32; 4]| (x..=x + w).contains(&(b[0] + b[2] / 2.0)) && (y..=y + h).contains(&(b[1] + b[3] / 2.0));
        self.nodes.iter().filter(|n| n.kind == NodeKind::Topic && within(n.bounds)).map(|n| n.id).collect()
    }

    /// Move a topic, or a frame with its topics; the frames and the links follow.
    pub fn place(&mut self, id: u32, x: f32, y: f32) -> Result<()> {
        let Some(n) = self.node(id) else { return Ok(()) };
        let by = [x - n.bounds[0], y - n.bounds[1]];
        let frames: Vec<(u32, Vec<u32>)> = self.nodes.iter().filter(|n| n.kind == NodeKind::Branch).map(|f| (f.id, self.inside(f.id))).collect();
        let moved: Vec<u32> = if n.kind == NodeKind::Branch { frames.iter().find(|f| f.0 == id).map_or(Vec::new(), |f| f.1.clone()) } else { Vec::new() };
        self.move_node(id, x, y)?;
        for t in &moved {
            let Some([x, y, ..]) = self.node(*t).map(|n| n.bounds) else { continue };
            self.move_node(*t, x + by[0], y + by[1])?;
        }
        for (f, topics) in &frames {
            if topics.contains(&id) {
                self.fit(*f, topics)?;
            }
        }
        self.reroute(|l| l.from == id || l.to == id || moved.contains(&l.from) || moved.contains(&l.to))
    }

    /// The frame round its topics.
    pub fn fit(&mut self, frame: u32, topics: &[u32]) -> Result<()> {
        let all: Vec<[f32; 4]> = topics.iter().filter_map(|t| self.node(*t)).map(|n| n.bounds).collect();
        let Some(at) = self.node(frame).map(|n| n.bounds_at.clone()).filter(|_| !all.is_empty()) else { return Ok(()) };
        let least = |k: usize| all.iter().map(|b| b[k]).fold(f32::MAX, f32::min) - FRAME;
        let most = |k: usize| all.iter().map(|b| b[k] + b[k + 2]).fold(f32::MIN, f32::max) + FRAME;
        let (x, y) = (least(0), least(1));
        self.splice(vec![(at, four([x, y, most(0) - x, most(1) - y]))])
    }

    fn reroute(&mut self, which: impl Fn(&Link) -> bool) -> Result<()> {
        let s = self.text()?;
        let mut edits = Vec::new();
        for (l, at) in self.links.iter().zip(&self.links_at).filter(|(l, _)| which(l)) {
            let Some(way) = self.way(l.from, l.from_row, l.to) else { continue };
            let fields = [
                ("Bounds", four(around(&way))),
                ("OriginRelative", "100.000000, 50.000000".to_string()),
                ("DestinationRelative", "0.000000, 50.000000".to_string()),
                ("Style", "2".to_string()),
                ("SegmentCount", "3".to_string()),
                ("Points", points(&way)),
            ];
            edits.extend(fields.into_iter().filter_map(|(tag, new)| Some((inner(s, at.clone(), tag)?, new))));
        }
        self.splice(edits)
    }
}

fn four(b: [f32; 4]) -> String {
    format!("{:.6}, {:.6}, {:.6}, {:.6}", b[0], b[1], b[2], b[3])
}

/// The corner and the size of a link.
fn around(way: &[[f32; 2]; 4]) -> [f32; 4] {
    let (a, z) = (way[0], way[3]);
    [a[0].min(z[0]), a[1].min(z[1]), (z[0] - a[0]).abs(), (z[1] - a[1]).abs()]
}

fn points(way: &[[f32; 2]; 4]) -> String {
    way.iter().map(|p| format!("<Point>{:.6}, {:.6}</Point>", p[0], p[1])).collect()
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The elements of the CK: in its 1 795 files all the tables are built the same, and all the frames.
const BRANCH: &str = include_str!("view_branch.xml");
const TOPIC: &str = include_str!("view_topic.xml");
const LINK: &str = include_str!("view_link.xml");

fn row_heights(s: &str, at: Range<usize>) -> Vec<f32> {
    let mut out = Vec::new();
    let mut p = at.start;
    while let Some(r) = inner(s, p..at.end, "Height") {
        out.push(s[r.clone()].trim().parse().unwrap_or(0.0));
        p = r.end;
    }
    out
}

/// Table cell texts: `<Cell><Text>…</Text>…`.
fn cell_texts(s: &str, at: Range<usize>) -> Vec<String> {
    let mut out = Vec::new();
    let mut p = at.start;
    while let Some(i) = s[p..at.end].find("<Cell>") {
        let start = p + i + 6;
        let end = s[start..at.end].find("</Cell>").map_or(at.end, |e| start + e);
        out.push(inner(s, start..end, "Text").map(|r| unescape(&s[r])).unwrap_or_default());
        p = end;
    }
    out
}
