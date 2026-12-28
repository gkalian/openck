//! The main menu and the toolbars of the CK: what is in them and in what order (docs/ck/main-window.md).
//! What OpenCK cannot do yet keeps its place and is greyed.

use openck_session::{Export, NavTest, Report, Shape, Table, Texts};

use crate::render_window::{Make, NavAct, Paint, View};

/// What a menu item or a button asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmd {
    Data,
    Save,
    Preferences,
    Check,
    Archive,
    Esl,
    Exit,
    Undo,
    Redo,
    FindText,
    Hotkeys,
    Toolbar,
    Statusbar,
    FormModels,
    HoverModels,
    Objects,
    Cells,
    Render,
    Preview,
    Batch,
    Warnings,
    Heightmap,
    Regions,
    Dialogue,
    Lod,
    GameSettings,
    About,
    Help,
    ShowHide,
    PickPrefs,
    OpenWindows,
    SceneInfo,
    Swap,
    MoveCells,
    Palette,
    /// LIP files for the sounds of dialogue.
    Lips,
    Clean,
    Json,
    RunGame,
    Export(Export),
    Scripts,
    CompileScripts,
    /// Done by the Render Window.
    View(View),
    Report(Report),
    /// The forms of a type in the Object Window.
    Type([u8; 4]),
    Job(Job),
}

/// What is done cell by cell, with a window of progress.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Job {
    GenerateWorld,
    CheckWorld,
    FinalizeWorld,
    ForceWorld,
    FinalizeInteriors,
    ForceAll,
    Islands,
    HeightsCell,
    HeightsWorld,
    HeightsAll,
    Tints,
    Bounds,
    Textures,
    Normals,
}

pub enum Item {
    /// The label, the key and the command; `None`: not made yet.
    Do(&'static str, &'static str, Option<Cmd>),
    Sub(&'static str, &'static [Item]),
    Line,
}

use Item::{Do, Line, Sub};

const fn soon(label: &'static str) -> Item {
    Do(label, "", None)
}

const fn export(label: &'static str, e: Export) -> Item {
    Do(label, "", Some(Cmd::Export(e)))
}

const fn report(label: &'static str, r: Report) -> Item {
    Do(label, "", Some(Cmd::Report(r)))
}

const fn view(label: &'static str, key: &'static str, v: View) -> Item {
    Do(label, key, Some(Cmd::View(v)))
}

const fn nav(label: &'static str, key: &'static str, a: NavAct) -> Item {
    view(label, key, View::Nav(a))
}

/// The menus in the CK's order. The items for consoles, version control and Bethesda.net are left out.
pub const MENU: &[(&str, &[Item])] = &[
    (
        "File",
        &[
            Do("Data…", "", Some(Cmd::Data)),
            Do("Save", "Ctrl+S", Some(Cmd::Save)),
            Sub(
                "Export",
                &[
                    report("Exterior Cell COC Data", Report::CocData),
                    report("Form Component Data for all non-World Forms", Report::Components),
                    export("Dialogue", Export::Dialogue),
                    export("Quest Stages", Export::QuestStages),
                    export("Quest Objectives", Export::Table(Table::QuestObjectives)),
                    export("Names", Export::Table(Table::Names)),
                    export("Topics", Export::Table(Table::Topics)),
                    export("Game Settings", Export::Table(Table::GameSettings)),
                    export("Books", Export::Texts(Texts::Books)),
                    export("Descriptions", Export::Table(Table::Descriptions)),
                    export("Faction Rank Names", Export::Table(Table::FactionRanks)),
                    export("Messages", Export::Texts(Texts::Messages)),
                    export("Actor Values", Export::Table(Table::ActorValues)),
                    export("Ammo", Export::Table(Table::Ammo)),
                    export("Body Part Data", Export::Table(Table::BodyParts)),
                    Line,
                    report("Ref Placements For Current Cell", Report::CellPlacements),
                    report("Ref Placements for Selection", Report::ChosenPlacements),
                    Line,
                    report("Non-Menu Dialogue Voice List", Report::VoiceList),
                    export("Actors/Voice Types", Export::Table(Table::Actors)),
                ],
            ),
            Do("Preferences…", "", Some(Cmd::Preferences)),
            Do("Validate Loaded Data", "", Some(Cmd::Check)),
            Do("Create Archive", "", Some(Cmd::Archive)),
            Line,
            Do("Compact Active File Form IDs", "", Some(Cmd::Esl)),
            Do("Convert Active File to Light Master", "", Some(Cmd::Esl)),
            Line,
            Do("Exit", "", Some(Cmd::Exit)),
        ],
    ),
    (
        "Edit",
        &[
            Do("Undo", "Ctrl+Z", Some(Cmd::Undo)),
            Do("Redo", "Ctrl+Y", Some(Cmd::Redo)),
            Line,
            view("Cut Render", "Ctrl+X", View::Cut),
            view("Copy Render", "Ctrl+C", View::Copy),
            view("Paste Render", "Ctrl+V", View::Paste),
            view("Paste in Place", "Ctrl+Shift+V", View::PasteInPlace),
            view("Duplicate", "Ctrl+D", View::Duplicate),
            Do("Search & Replace…", "", Some(Cmd::Swap)),
            Line,
            Do("Find Text", "", Some(Cmd::FindText)),
            Line,
            Do("Render Window Hotkeys", "", Some(Cmd::Hotkeys)),
            Do("Render Window Picking Preferences", "", Some(Cmd::PickPrefs)),
        ],
    ),
    (
        "View",
        &[
            Do("Toolbar", "", Some(Cmd::Toolbar)),
            Do("Statusbar", "", Some(Cmd::Statusbar)),
            Do("Object Window", "", Some(Cmd::Objects)),
            Do("Cell View Window", "", Some(Cmd::Cells)),
            // Ours: the CK's one cannot be closed.
            Do("Render Window", "", Some(Cmd::Render)),
            Do("Scene Info Window", "", Some(Cmd::SceneInfo)),
            Do("Open Windows…", "", Some(Cmd::OpenWindows)),
            Do("Preview Window", "", Some(Cmd::Preview)),
            Do("Show/Hide Window", "", Some(Cmd::ShowHide)),
            // Ours: the CK shows no models there.
            Do("Models in Forms", "", Some(Cmd::FormModels)),
            Do("Model at the Pointer", "", Some(Cmd::HoverModels)),
            Do("Reference Batch Action Window", "-", Some(Cmd::Batch)),
            Line,
            view("Current Cell Only", "N", View::Show("Single cell")),
            Line,
            view("Markers", "M", View::Show("Markers")),
            view("Light Markers", "Ctrl+I", View::Show("Light markers")),
            view("Sound Markers", "Ctrl+N", View::Show("Sound markers")),
            view("Light Radius", "L", View::Show("Light radius")),
            view("Wireframe", "7", View::Show("Wireframe")),
            view("Bright Light", "A", View::Show("Bright lights")),
            view("Sky", "6", View::Show("Sky")),
            view("Image space", "", View::Show("Image space")),
            view("Grass", "8", View::Show("Grass")),
            view("Fog", "Ctrl+5", View::Show("Fog")),
            view("Collision Geometry", "F4", View::Show("Collision Geometry")),
            view("Leaves", "", View::Show("Leaves")),
            view("Trees", "Alt+T", View::Show("Trees")),
            view("Distant LOD", "", View::Show("Distant LOD")),
            view("LOD in the loaded cells", "", View::Show("LOD in the loaded cells")),
            view("Occlusion Planes", "U", View::Show("Occlusion Planes")),
            Line,
            view("Isometric", "C", View::NextAngle),
            view("Top", "T", View::Top),
            Line,
            soon("Depth Biasing"),
            Do("Render Window Hotkeys", "", Some(Cmd::Hotkeys)),
            view("Refresh Render Window", "F5", View::Refresh),
            Do("Warnings", "", Some(Cmd::Warnings)),
        ],
    ),
    (
        "World",
        &[
            Do("World Spaces…", "", Some(Cmd::Type(*b"WRLD"))),
            Do("Regions…", "", Some(Cmd::Regions)),
            Do("Cells…", "", Some(Cmd::Cells)),
            Line,
            Do("World LOD…", "", Some(Cmd::Lod)),
            Line,
            Sub(
                "World Testing And Reports",
                &[
                    report("Test Models", Report::Models),
                    report("Test Icons/Textures", Report::Textures),
                    report("Test All Cells", Report::Cells),
                    report("Test Interior Cells", Report::Interiors),
                    report("Output Model Size List", Report::ModelSizes),
                    Line,
                    soon("Update Distant LOD Data"),
                    Do("Update Model Bounds", "", Some(Cmd::Job(Job::Bounds))),
                    Do("Update Model Texture Lists", "", Some(Cmd::Job(Job::Textures))),
                    report("Analyze Archive Data", Report::Archives),
                    Do("Recalc Land Normals", "", Some(Cmd::Job(Job::Normals))),
                    Line,
                    report("Find equipment with 100% condition rating", Report::Condition),
                    report("View all locks", Report::Locks),
                    report("View leveled actors by encounter zone", Report::LeveledActors),
                    report("Validate water geometry", Report::Water),
                    report("Output MapMarker Data", Report::MapMarkers),
                ],
            ),
            report("View Render Test Failures…", Report::RenderFailures),
            report("View BetaComment Data…", Report::Comments),
            Line,
            soon("Run Havok Sim"),
            view("Update Lighting and Effects", "", View::Show("Animated lights")),
            Line,
            view("Landscape Editing", "H", View::Landscape),
            Do("Object Palette Editing", "", Some(Cmd::Palette)),
            Do("Heightmap Editing", "", Some(Cmd::Heightmap)),
            Line,
            soon("Create Local Maps"),
            Do("Adjust Exterior Cells…", "", Some(Cmd::MoveCells)),
            report("Validate room/portal alignment", Report::Rooms),
            soon("Align tangent space at NIF intersection"),
            soon("Generate LOS"),
            Line,
            Do("Generate Max Height Data For Current Cell", "", Some(Cmd::Job(Job::HeightsCell))),
            Do("Generate Max Height Data For World", "", Some(Cmd::Job(Job::HeightsWorld))),
            Do("Generate Max Height Data For ALL Worlds", "", Some(Cmd::Job(Job::HeightsAll))),
        ],
    ),
    (
        "NavMesh",
        &[
            Sub(
                "Generation",
                &[
                    nav("Object-Based Generation", "", NavAct::GenerateOn),
                    nav("Havok-Based Generation", "", NavAct::GenerateOwn),
                    nav("Recast-Based Generation", "3", NavAct::Generate),
                    nav("Advanced", "4", NavAct::Advanced),
                ],
            ),
            Do("Auto Generate WorldSpace", "", Some(Cmd::Job(Job::GenerateWorld))),
            Line,
            report("Check NavMeshes", Report::CellNavmeshes),
            nav("Finalize Cell NavMeshes", "Ctrl+F1", NavAct::Finalize),
            nav("Find Cover Edges", "Ctrl+F2", NavAct::Cover),
            Line,
            nav("Move Selection To Separate NavMesh", "", NavAct::Separate),
            Line,
            nav("Navmesh Draw Mode", "W", NavAct::NextLook),
            nav("Draw Cover", "", NavAct::DrawCover),
            Line,
            nav("Clear Generated Cover", "", NavAct::ClearComputed),
            nav("Clear Cover", "", NavAct::ClearCover),
            nav("Remove Cell NavMeshes", "", NavAct::RemoveCell),
            Line,
            Do("Check Worldspace Cells for Finalize", "", Some(Cmd::Job(Job::CheckWorld))),
            Do("Finalize WorldSpace", "", Some(Cmd::Job(Job::FinalizeWorld))),
            Do("Force Finalize Full WorldSpace", "", Some(Cmd::Job(Job::ForceWorld))),
            Do("Finalize All Interiors", "", Some(Cmd::Job(Job::FinalizeInteriors))),
            Do("Force Finalize All Spaces", "", Some(Cmd::Job(Job::ForceAll))),
            Do("Remove All AutoGen Islands", "", Some(Cmd::Job(Job::Islands))),
            Line,
            nav("Set Cell Auto Generated", "", NavAct::SetAuto),
            nav("Clear Cell Auto Generated", "", NavAct::ClearAuto),
            report("Audit Navmesh Report", Report::NavAudit),
            Line,
            nav("Normal Pathing Test", "", NavAct::Path(NavTest::Normal)),
            nav("Cover Test", "", NavAct::Path(NavTest::Cover)),
            nav("Dodge Test", "", NavAct::Path(NavTest::Dodge)),
            nav("Flee Test", "", NavAct::Path(NavTest::Flee)),
            nav("Hide Test", "", NavAct::Path(NavTest::Hide)),
            nav("LOS Test", "", NavAct::Path(NavTest::Sight)),
            nav("ClosePoint Test", "", NavAct::Path(NavTest::Close)),
            nav("Safe Straight Line Test", "", NavAct::Path(NavTest::Straight)),
            Line,
            Sub(
                "Navmesh Test Mode",
                &[nav("Draw Path Only", "", NavAct::Paint(Paint::Way)), nav("Draw Cost", "", NavAct::Paint(Paint::Cost)), nav("Draw Heuristic", "", NavAct::Paint(Paint::Heuristic)), nav("Draw Fitness", "", NavAct::Paint(Paint::Fitness)), nav("Draw PathSmoother Bounds", "", NavAct::Paint(Paint::Gates))],
            ),
            soon("Update Obstacle Manager"),
            Line,
            nav("Select Triangle By Index", "Ctrl+F", NavAct::Find),
        ],
    ),
    (
        "Character",
        &[
            Do("Actor Values…", "", Some(Cmd::Type(*b"AVIF"))),
            Line,
            Do("Filtered Dialogue…", "", Some(Cmd::Dialogue)),
            Line,
            report("Export Relationship Data", Report::Relationships),
            Line,
            export("Export Dialogue…", Export::Dialogue),
            report("Export Scene Scripts…", Report::SceneLines),
            report("List Neutral Emotion Dialogue", Report::NeutralDialogue),
            report("Quest Voice Asset Totals", Report::VoiceTotals),
            Do("Update NPC Body Tint Colors", "", Some(Cmd::Job(Job::Tints))),
            Line,
            report("Edit Player Dialogue", Report::PlayerDialogue),
            report("Quest Aliases", Report::Aliases),
        ],
    ),
    (
        "Gameplay",
        &[
            Do("Settings…", "", Some(Cmd::GameSettings)),
            Line,
            Do("Papyrus Script Manager", "", Some(Cmd::Scripts)),
            Do("Compile Papyrus Scripts…", "", Some(Cmd::CompileScripts)),
            Line,
            Do("Animations…", "", Some(Cmd::Type(*b"IDLE"))),
            Do("Facial Animation…", "", Some(Cmd::Lips)),
            Do("Camera Paths…", "", Some(Cmd::Type(*b"CPTH"))),
            Do("Default Objects…", "", Some(Cmd::Type(*b"DOBJ"))),
            Do("Validate Forms", "", Some(Cmd::Check)),
        ],
    ),
    ("Help", &[Do("Contents", "", Some(Cmd::Help)), Line, Do("About OpenCK", "", Some(Cmd::About))]),
];

/// The first items of «Extensions», the menu of what the CK does not have; the application adds the settings to them.
pub const EXTENSIONS: &[Item] = &[
    Do("Clean Plugin…", "", Some(Cmd::Clean)),
    Do("Export to JSON…", "", Some(Cmd::Json)),
    Do("Run the game", "", Some(Cmd::RunGame)),
];

pub struct Button<C = Cmd> {
    /// The number of the picture in the CK's strip.
    pub icon: usize,
    pub tip: &'static str,
    /// `None`: not made yet.
    pub cmd: Option<C>,
}

/// `None` is a separator.
pub type Bar<C = Cmd> = [Option<Button<C>>];

const fn b<C: Copy>(icon: usize, tip: &'static str, cmd: Option<C>) -> Option<Button<C>> {
    Some(Button { icon, tip, cmd })
}

const fn n(icon: usize, tip: &'static str, a: NavAct) -> Option<Button> {
    b(icon, tip, Some(Cmd::View(View::Nav(a))))
}

const fn m(icon: usize, tip: &'static str, what: Make, shape: Shape) -> Option<Button> {
    b(icon, tip, Some(Cmd::View(View::Make(what, shape))))
}

/// The main toolbar. Version control and the three «hot-load it into game» buttons are hidden by the CK itself unless its
/// ini asks for them.
pub const MAIN: &Bar = &[
    b(1, "Load Master/Plugin Files", Some(Cmd::Data)),
    b(2, "Save Plugin (Ctrl+S)", Some(Cmd::Save)),
    b(3, "Preferences", Some(Cmd::Preferences)),
    None,
    b(4, "Undo (Ctrl+Z)", Some(Cmd::Undo)),
    b(5, "Redo (Ctrl+Y)", Some(Cmd::Redo)),
    None,
    b(6, "Snap to Grid (Q)", Some(Cmd::View(View::SnapGrid))),
    b(7, "Snap to Angle (Ctrl+Q)", Some(Cmd::View(View::SnapAngle))),
    b(47, "Local gizmo orientation", Some(Cmd::View(View::LocalAxes))),
    None,
    b(8, "World (Heightmap) Editing", Some(Cmd::Heightmap)),
    b(9, "Landscape Editing (H)", Some(Cmd::View(View::Landscape))),
    b(10, "Run Havok Sim", None),
    b(43, "Animate Lights and Effects", Some(Cmd::View(View::Show("Animated lights")))),
    None,
    b(11, "Toggle Lights (A)", Some(Cmd::View(View::Show("Bright lights")))),
    b(12, "Toggle Sky (6)", Some(Cmd::View(View::Show("Sky")))),
    b(42, "Toggle Grass (8)", Some(Cmd::View(View::Show("Grass")))),
    None,
    b(15, "Open Filtered Dialogue window", Some(Cmd::Dialogue)),
    None,
    b(17, "NavMesh Mode (Ctrl+E)", Some(Cmd::View(View::Navmesh))),
    None,
    m(25, "Create Trigger", Make::Trigger, Shape::Box),
    m(26, "Create a Multibound Cube", Make::Multibound, Shape::Box),
    m(27, "Create a Multibound Sphere", Make::Multibound, Shape::Sphere),
    m(28, "Create an Occlusion Plane", Make::Occlusion, Shape::Plane),
    m(41, "Create an Occlusion Cube", Make::Occlusion, Shape::Box),
    b(32, "Join/Break Occlusion Planes", None),
    m(31, "Create a Roombound", Make::Room, Shape::Box),
    b(29, "Enter Portal Mode (Ctrl+P)", Some(Cmd::View(View::PortalMode))),
    b(34, "Create a Portal", Some(Cmd::View(View::Portal))),
    b(33, "Link Portal to Room", Some(Cmd::View(View::LinkPortal))),
    b(35, "Detach Portal from Room", Some(Cmd::View(View::DetachPortal))),
    b(36, "Join Rooms", Some(Cmd::View(View::JoinRooms))),
    None,
    m(23, "Create a Sound Emitter", Make::Sound, Shape::Line),
    m(24, "Create an Acoustic Space", Make::Acoustic, Shape::Box),
    None,
    m(37, "Create a Collision Plane", Make::Collision, Shape::Plane),
    m(38, "Create a Collision Cube", Make::Collision, Shape::Box),
    m(39, "Create a Collision Sphere", Make::Collision, Shape::Sphere),
    m(44, "Create a Current Plane", Make::Current, Shape::Plane),
    m(45, "Create a Current Cube", Make::Current, Shape::Box),
    m(46, "Create a Current Sphere", Make::Current, Shape::Sphere),
];

/// The «Navmesh» window.
pub const NAVMESH: &Bar = &[
    n(0, "Select triangles (T)", NavAct::Triangles),
    n(1, "Select vertices (V)", NavAct::Vertices),
    n(2, "Select edges (G)", NavAct::Edges),
    None,
    n(10, "View mode: standard (W)", NavAct::Standard),
    n(11, "View mode: on top (W)", NavAct::OnTop),
    n(12, "View mode: navmesh only (W)", NavAct::Only),
    None,
    n(3, "Test navmesh", NavAct::Path(NavTest::Normal)),
    b(27, "Balance for Optimization", None),
    n(21, "Find cover edges for current cell (Ctrl-F2)", NavAct::Cover),
    n(19, "Finalize current cell's navmeshes (Ctrl-F1)", NavAct::Finalize),
    n(22, "Open navmesh generation dialog (Ctrl-F3)", NavAct::Generate),
    n(23, "Open advanced navmesh generation dialog (Ctrl-F4)", NavAct::Advanced),
    None,
    n(6, "Flood fill (F)", NavAct::Flood),
    n(7, "Inverse flood fill (I)", NavAct::Inverse),
    n(17, "Delete selected object (R)", NavAct::Delete),
    n(18, "Deselect (D)", NavAct::Deselect),
    b(26, "Cut selected object", None),
    None,
    n(4, "Find triangle (Ctrl-F)", NavAct::Find),
    n(5, "Create triangle/quad (A)", NavAct::Create),
    n(13, "Drop vertices", NavAct::Drop),
    n(14, "Edge rotate", NavAct::Rotate),
    n(15, "Edit cover for edge", NavAct::EdgeCover),
    n(16, "Merge vertices (Q)", NavAct::Merge),
    None,
    n(8, "Toggle water (O)", NavAct::Water),
    n(9, "Toggle preferred pathing (P)", NavAct::Preferred),
    None,
    m(28, "Negative Box", Make::NavCut, Shape::Box),
    m(29, "Negative Sphere", Make::NavCut, Shape::Sphere),
    m(30, "Negative Plane", Make::NavCut, Shape::Plane),
];

/// What the toolbar of the Heightmap Editor asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HeightAct {
    Save,
    Undo,
    Grid,
    Mask,
    Select,
    Flatten,
    Raise,
    Lower,
    Smooth,
    Noise,
    Overview,
    Lasso,
    Smudge,
    /// The map in three dimensions.
    Solid,
    Paint,
    Sample,
}

/// The toolbar of the Heightmap Editor.
pub const HEIGHT: &Bar<HeightAct> = &[
    b(0, "Save", Some(HeightAct::Save)),
    None,
    b(1, "Undo", Some(HeightAct::Undo)),
    None,
    b(2, "Toggle Grid", Some(HeightAct::Grid)),
    b(3, "Color Masking", Some(HeightAct::Mask)),
    b(4, "Selection", Some(HeightAct::Select)),
    b(5, "Lasso", Some(HeightAct::Lasso)),
    None,
    b(6, "Flatten", Some(HeightAct::Flatten)),
    b(7, "Raise Terrain", Some(HeightAct::Raise)),
    b(8, "Lower Terrain", Some(HeightAct::Lower)),
    b(9, "Smooth Terrain", Some(HeightAct::Smooth)),
    b(10, "Add Noise", Some(HeightAct::Noise)),
    b(11, "Smudge Terrain", Some(HeightAct::Smudge)),
    None,
    b(12, "Preview Terrain", Some(HeightAct::Solid)),
    b(13, "Toggle Overview", Some(HeightAct::Overview)),
    None,
    b(14, "Paint Terrain", Some(HeightAct::Paint)),
    None,
    b(15, "Sample Terrain Height", Some(HeightAct::Sample)),
];

/// The «Hotkeys» window after the keys that can be changed ([`crate::render_window::keys::KEYS`]): a heading, then the keys and what they do.
pub const HOTKEYS: &[(&str, &[(&str, &str)])] = &[
    (
        "Keys that are always the same",
        &[
            ("H", "Landscape Editing"),
            ("Ctrl+E", "Navmesh editing"),
            ("Ctrl+C  X  V", "Copy, cut, paste"),
            ("Ctrl+Shift+V", "Paste in Place"),
            ("X   Y   Z", "With a drag: move along the axis"),
            ("S", "With a drag: the scale; the radius of a lamp"),
            ("Alt+S", "With a drag: the angle of a spot light"),
            ("Ctrl+Alt+S", "With a drag: how far a lamp fades"),
            ("Alt+B", "With a drag: the shadow depth bias of a lamp"),
            ("Space   V", "With the mouse: move the camera, come closer"),
        ],
    ),
    (
        "Navmesh editing",
        &[
            ("Ctrl+RMB", "New vertex"),
            ("Z", "Drag up and down"),
            ("T   V   G", "Select triangles, vertices, edges"),
            ("A", "Create triangle/quad (A)"),
            ("Q   M", "Merge vertices (Q)"),
            ("S", "Edge rotate"),
            ("F", "Flood fill or drop vertices"),
            ("I", "Inverse flood fill (I)"),
            ("P", "Preferred pathing; ledge between two edges"),
            ("O", "Toggle water (O)"),
            ("Ctrl+L", "Not for large creatures"),
            ("Ctrl+Alt+W", "Mark the water"),
            ("H   Ctrl+H", "Hide the selected, show all"),
            ("C", "Look at the selected"),
            ("E", "Edit cover for edge"),
            ("Tab   Ctrl+Tab", "The next pair of vertices along the border"),
        ],
    ),
];

/// The menu label of a command.
/// The command of a menu item by its English name.
pub fn command_of(name: &str) -> Option<Cmd> {
    fn find(items: &'static [Item], name: &str) -> Option<Cmd> {
        items.iter().find_map(|i| match i {
            Do(l, _, c) if *l == name => *c,
            Sub(_, inner) => find(inner, name),
            _ => None,
        })
    }
    MENU.iter().find_map(|m| find(m.1, name))
}

pub fn label(c: Cmd) -> &'static str {
    fn find(items: &'static [Item], c: Cmd) -> Option<&'static str> {
        items.iter().find_map(|i| match i {
            Do(l, _, Some(x)) if *x == c => Some(*l),
            Sub(_, inner) => find(inner, c),
            _ => None,
        })
    }
    MENU.iter().find_map(|m| find(m.1, c)).unwrap_or("")
}

/// The command of a menu item by its English label.
pub fn by_label(label: &str) -> Option<Cmd> {
    fn find(items: &'static [Item], label: &str) -> Option<Cmd> {
        items.iter().find_map(|i| match i {
            Do(l, _, c) if *l == label => *c,
            Sub(_, inner) => find(inner, label),
            _ => None,
        })
    }
    MENU.iter().find_map(|m| find(m.1, label))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk(items: &'static [Item], f: &mut dyn FnMut(&'static str, Option<Cmd>)) {
        for i in items {
            match i {
                Do(label, _, cmd) => f(label, *cmd),
                Sub(label, items) => {
                    f(label, None);
                    walk(items, f);
                }
                Line => {}
            }
        }
    }

    #[test]
    fn as_in_the_ck() {
        assert_eq!(MENU.iter().map(|m| m.0).collect::<Vec<_>>(), ["File", "Edit", "View", "World", "NavMesh", "Character", "Gameplay", "Help"]);
        assert_eq!(NAVMESH.iter().flatten().count(), 28);
        assert_eq!(MAIN.iter().flatten().count(), 37);
        for (bar, pictures) in [(MAIN, 52), (NAVMESH, 31)] {
            let mut seen = std::collections::BTreeSet::new();
            assert!(bar.iter().flatten().all(|b| b.icon < pictures && seen.insert(b.icon)), "each picture once");
        }
    }

    #[test]
    fn everything_is_translated() {
        let mut all: Vec<&str> = Vec::new();
        for (name, items) in MENU {
            all.push(name);
            walk(items, &mut |label, _| all.push(label));
        }
        walk(EXTENSIONS, &mut |label, _| all.push(label));
        all.extend(MAIN.iter().chain(NAVMESH).flatten().map(|b| b.tip));
        all.extend(HEIGHT.iter().flatten().map(|b| b.tip));
        all.extend(HOTKEYS.iter().flat_map(|(h, keys)| keys.iter().map(|k| k.1).chain([*h])));
        all.sort();
        all.dedup();
        let missing: Vec<&str> = all.into_iter().filter(|s| !crate::i18n::has(s)).collect();
        assert!(missing.is_empty(), "{missing:#?}");
    }

    #[test]
    fn switches_exist() {
        let w = crate::render_window::RenderWindow::default();
        let mut check = |label: &'static str, cmd: Option<Cmd>| {
            if let Some(Cmd::View(v @ View::Show(_))) = cmd {
                assert!(w.state(v).1.is_some(), "{label}");
            }
        };
        MENU.iter().for_each(|m| walk(m.1, &mut check));
        MAIN.iter().flatten().for_each(|b| check(b.tip, b.cmd));
    }
}
