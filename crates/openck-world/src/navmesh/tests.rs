use crate::navmesh::check::{Kind, check_geometry};
use crate::navmesh::navi::{NavmeshInfo, Rules, info_of};
use crate::navmesh::nvnm::*;

fn square() -> Geometry {
    // A square of two triangles: 0-1-2 and 0-2-3, shared edge 0-2. The second one's edge 2-3 is a transition.
    Geometry {
        version: 12,
        crc: 0,
        parent: Parent::Grid {
            world: 0x3C,
            x: 2,
            y: -3,
        },
        vertices: vec![
            [8192.0, -12288.0, 0.0],
            [8292.0, -12288.0, 0.0],
            [8292.0, -12188.0, 10.0],
            [8192.0, -12188.0, 10.0],
        ],
        triangles: vec![
            Triangle {
                vertices: [0, 1, 2],
                edges: [-1, -1, 1],
                flags: tri_flags::PREFERRED,
                cover: 0,
            },
            Triangle {
                vertices: [0, 2, 3],
                edges: [0, 0, -1],
                flags: tri_flags::EDGE_LINK[1],
                cover: 0,
            },
        ],
        edge_links: vec![EdgeLink {
            kind: 0,
            navmesh: 0x0100_0801,
            triangle: 4,
        }],
        doors: vec![Door {
            triangle: 1,
            crc: 0,
            door: 0x1234,
        }],
        cover_triangles: vec![],
        grid: Some(Grid {
            divisor: 1,
            size: [100.0, 100.0],
            min: [8192.0, -12288.0, 0.0],
            max: [8292.0, -12188.0, 10.0],
            cells: vec![vec![0, 1]],
        }),
        tail: vec![],
    }
}

#[test]
fn nvnm_round_trip() {
    let g = square();
    let b = g.encode();
    assert_eq!(Geometry::decode(&b).unwrap(), g);
    // An interior.
    let mut g2 = g.clone();
    g2.parent = Parent::Cell(0x0101_0203);
    g2.grid = None;
    assert_eq!(Geometry::decode(&g2.encode()).unwrap(), g2);
    // Truncated data is an error, not a panic.
    assert!(Geometry::decode(&b[..b.len() - 3]).is_err());
    assert!(Geometry::decode(&b[..10]).is_err());
}

#[test]
fn geometry_checks() {
    let mut g = square();
    let mut k = Vec::new();
    check_geometry(&g, &mut k);
    assert!(k.is_empty(), "{k:?}");
    // Breaking it: a vertex outside the list, an edge to nowhere.
    g.triangles[0].vertices[1] = 9;
    g.triangles[1].edges[0] = 7;
    check_geometry(&g, &mut k);
    assert!(k.contains(&Kind::BadVertex { triangle: 0 }));
    assert!(k.contains(&Kind::BadEdge {
        triangle: 1,
        edge: 0
    }));
    // The neighbour does not refer back.
    let mut g = square();
    g.triangles[1].edges[0] = -1;
    let mut k = Vec::new();
    check_geometry(&g, &mut k);
    assert_eq!(
        k,
        vec![Kind::OneWayEdge {
            triangle: 0,
            edge: 2
        }]
    );
}

#[test]
fn nvmi_from_geometry() {
    let g = square();
    let i = info_of(0x0800, &g, Rules::default());
    assert_eq!(i.edge_links, vec![0x0100_0801]);
    // The transition is at a non-preferred triangle.
    assert!(i.preferred_links.is_empty());
    assert_eq!(i.preferred, 0.5);
    // The island is now computed by the CK rule (bounds.rs).
    assert!(i.island.is_some() && i.flags & 0x20 != 0);

    let b = i.encode();
    assert_eq!(NavmeshInfo::decode(&b).unwrap(), i);
    // Merging: the previous neighbour order and island are kept.
    let mut old = i.clone();
    old.edge_links = vec![0x0100_0801];
    old.flags = 0x20;
    old.has_island = 1;
    old.island = Some(crate::navmesh::navi::Island {
        // The bounds are the same as the navmesh's: the previous island fits.
        min: i.island.as_ref().unwrap().min,
        max: i.island.as_ref().unwrap().max,
        triangles: vec![[0, 1, 2]],
        vertices: vec![[0.0; 3]; 3],
    });
    old.location[0] += 0.001;
    let m = crate::navmesh::navi::merge(Some(&old), i.clone());
    assert_eq!(m, old);
    assert_eq!(NavmeshInfo::decode(&m.encode()).unwrap(), m);
}

#[test]
fn mesh_edit() {
    use crate::navmesh::mesh::MeshError;
    let mut g = square();
    // A new triangle at edge 1-2; clockwise winding is flipped.
    let v = g.add_vertex([8392.0, -12238.0, 5.0]).unwrap();
    let t = g.add_triangle([1, 2, v]).unwrap();
    assert_eq!(g.triangles[t].vertices, [1, v, 2]);
    assert_eq!(g.triangles[t].edges, [-1, -1, 0]);
    assert_eq!(g.triangles[0].edges, [-1, t as i16, 1]);
    let mut k = Vec::new();
    check_geometry(&g, &mut k);
    assert!(k.is_empty(), "{k:?}");
    // A second time, without area, across a taken edge, a nonexistent vertex.
    assert_eq!(g.add_triangle([1, v, 2]), Err(MeshError::EdgeTaken(t)));
    assert_eq!(g.add_triangle([1, 1, 2]), Err(MeshError::Flat));
    assert_eq!(g.add_triangle([1, 2, 99]), Err(MeshError::NoVertex(99)));
    let far = g.add_vertex([8200.0, -12100.0, 0.0]).unwrap();
    assert_eq!(
        g.add_triangle([0, 2, far]),
        Err(MeshError::HasNeighbour {
            triangle: 0,
            edge: 2
        }),
        "у ребра 0-2 треугольники с обеих сторон"
    );
    // Edge 2-3 is taken by a transition.
    assert_eq!(
        g.add_triangle([3, 2, far]),
        Err(MeshError::HasNeighbour {
            triangle: 1,
            edge: 1
        })
    );
    // Moving: a normal one and one that flips (then the vertex stays).
    assert_eq!(
        g.move_vertex(v as usize, [8400.0, -12230.0, 0.0]),
        Ok(vec![t])
    );
    let before = g.vertices[v as usize];
    assert_eq!(
        g.move_vertex(v as usize, [8000.0, -12230.0, 0.0]),
        Err(MeshError::Flipped(t))
    );
    assert_eq!(g.vertices[v as usize], before);
    // Deletion: indices do not change, neighbours lose the edge, the triangle is not in the grid.
    assert_eq!(
        g.remove_triangle(1),
        Err(MeshError::HasNeighbour {
            triangle: 1,
            edge: 1
        })
    );
    assert!(g.clear_link(1, 1).is_some());
    g.remove_triangle(1).unwrap();
    assert_eq!(g.triangles.len(), 3);
    assert_eq!(g.triangles[0].edges, [-1, t as i16, -1]);
    assert!(g.doors.is_empty() && g.edge_links.is_empty());
    assert_eq!(g.remove_triangle(1), Err(MeshError::NoTriangle(1)));
    assert_eq!(crate::navmesh::grid::build(&g).unwrap().cells, [vec![0, 2]]);
    k.clear();
    check_geometry(&g, &mut k);
    assert!(k.is_empty(), "{k:?}");
    assert_eq!(
        g.set_flags(0, tri_flags::EDGE_LINK[0], true),
        Err(MeshError::ReservedFlags)
    );
    g.set_flags(0, tri_flags::PREFERRED, false).unwrap();
    assert_eq!(g.triangles[0].flags, 0);
}

/// The CK takes the last triangle into the place of the deleted one.
#[test]
fn triangle_taken_out() {
    let mut g = sheet();
    g.cover_triangles = vec![2, 5, 7];
    g.doors = vec![crate::navmesh::nvnm::Door { triangle: 7, crc: 0, door: 1 }];
    let moved = g.triangles[7];
    assert_eq!(g.take_triangle(2), None, "a live one stays");
    g.remove_triangle(2).unwrap();
    assert_eq!(g.take_triangle(2), Some(7));
    assert_eq!((g.triangles.len(), g.triangles[2].vertices), (7, moved.vertices));
    assert_eq!((&g.cover_triangles[..], g.doors[0].triangle), (&[2, 5][..], 2));
    sound(&g);
    g.remove_triangle(6).unwrap();
    assert_eq!(g.take_triangle(6), None, "the last one: nothing to move");
    sound(&g);
}

/// With triangle 0 deleted the flag goes round from the first live one.
#[test]
fn reachable_without_the_first() {
    let mut g = sheet();
    g.remove_triangle(0).unwrap();
    assert!(g.mark_reachable().is_empty());
    assert_eq!(g.triangles.iter().filter(|t| t.flags & tri_flags::FOUND != 0).count(), 7);
}

#[test]
fn links_renumber() {
    let mut g = square();
    let l = |t| EdgeLink {
        kind: 0,
        navmesh: 0x0100_0802,
        triangle: t,
    };
    g.set_link(0, 0, l(7)).unwrap();
    g.set_link(0, 1, l(8)).unwrap();
    assert!(g.set_link(0, 1, l(9)).is_err());
    // The first one is removed and the last one took its place (as in the CK), the contents are the same.
    assert_eq!(g.clear_link(1, 1).unwrap().triangle, 4);
    assert_eq!(g.link_of(0, 0).unwrap().triangle, 7);
    assert_eq!(g.link_of(0, 1).unwrap().triangle, 8);
    assert_eq!(g.triangles[0].edges[1], 0);
    assert_eq!(g.edge_links.len(), 2);
    assert!(g.clear_link(1, 1).is_none());
}

#[test]
fn grid_divisor() {
    use crate::navmesh::grid::divisor;
    let d: Vec<u32> = [1, 16, 17, 49, 50, 99, 100, 449, 450, 499, 500, 3342]
        .map(divisor)
        .to_vec();
    assert_eq!(d, [1, 1, 2, 2, 3, 3, 4, 10, 11, 11, 12, 12]);
}

#[test]
fn mark_reachable() {
    let mut g = square();
    g.triangles[1].flags |= tri_flags::FOUND;
    // A separate triangle not connected to the square.
    let a = g.add_vertex([8500.0, -12288.0, 0.0]).unwrap();
    let b = g.add_vertex([8600.0, -12288.0, 0.0]).unwrap();
    let c = g.add_vertex([8600.0, -12188.0, 0.0]).unwrap();
    let t = g.add_triangle([a, b, c]).unwrap();
    assert_eq!(g.triangles[t].flags, 0, "новому флаг ставится при записи");
    assert_eq!(g.mark_reachable(), [t]);
    let found: Vec<bool> = g.triangles.iter().map(|x| x.flags & tri_flags::FOUND != 0).collect();
    assert_eq!(found, [true, true, false]);
    // A transition is not a path: without edge 0-2, triangle 1 cannot be reached.
    g.triangles[0].edges[2] = -1;
    g.triangles[1].edges[0] = -1;
    assert_eq!(g.mark_reachable(), [1, t]);
    // A single triangle gets the flag, as 680 of the 684 such in the data do.
    g.triangles.truncate(1);
    g.triangles[0].flags = 0;
    assert!(g.mark_reachable().is_empty());
    assert_ne!(g.triangles[0].flags & tri_flags::FOUND, 0);
}

/// The mesh is whole: no check fails and no live triangle is flipped.
fn sound(g: &Geometry) {
    let mut k = Vec::new();
    check_geometry(g, &mut k);
    assert!(k.is_empty(), "{k:?}");
    for t in g.triangles.iter().filter(|t| !g.degenerate(t)) {
        let [a, b, c] = t.vertices.map(|v| g.vertices[usize::from(v)]);
        assert!(crate::navmesh::mesh::area2(a, b, c) > 0.0);
    }
}

/// A 2 × 2 grid of squares: vertices 0–8 by rows, 8 triangles, all diagonals from the south-west.
fn sheet() -> Geometry {
    let mut g = Geometry { vertices: Vec::new(), triangles: Vec::new(), edge_links: Vec::new(), doors: Vec::new(), grid: None, ..square() };
    for i in 0..9 {
        g.add_vertex([(i % 3) as f32 * 100.0, (i / 3) as f32 * 100.0, 0.0]).unwrap();
    }
    for v in [0, 1, 3, 4] {
        g.add_triangle([v, v + 1, v + 4]).unwrap();
        g.add_triangle([v, v + 4, v + 3]).unwrap();
    }
    sound(&g);
    g
}

#[test]
fn vertices_move_together() {
    let mut g = sheet();
    // One by one the middle row would flip triangles, together it does not.
    let far = [(6, [0.0, 900.0, 0.0]), (7, [100.0, 900.0, 0.0]), (8, [200.0, 900.0, 0.0]), (3, [0.0, 700.0, 0.0]), (4, [100.0, 700.0, 0.0]), (5, [200.0, 700.0, 0.0])];
    assert_eq!(g.move_vertices(&far).unwrap().len(), 8);
    sound(&g);
    let before = g.clone();
    assert!(g.move_vertices(&[(0, [0.0, -10.0, 0.0]), (4, [100.0, -500.0, 0.0])]).is_err());
    assert_eq!(g, before, "an error leaves everything in place");
}

/// No two deleted triangles at one vertex: the CK takes those for joined ones.
#[test]
fn deleted_lie_apart() {
    let mut g = sheet();
    let (live, at) = (g.triangles[7].vertices, g.vertices.clone());
    for t in &mut g.triangles[..7] {
        *t = Triangle { vertices: [0; 3], edges: [-1; 3], ..*t };
    }
    g.spread_deleted();
    let places = |g: &Geometry| g.triangles.iter().filter(|t| g.degenerate(t)).map(|t| t.vertices[0]).collect::<std::collections::BTreeSet<_>>().len();
    assert_eq!((places(&g), g.triangles[7].vertices, &g.vertices), (7, live, &at));
    let done = g.clone();
    g.spread_deleted();
    assert_eq!(g, done, "nothing to do the second time");
    // More of them than vertices: new ones at the same place.
    g.vertices.truncate(3);
    g.triangles.truncate(7);
    g.triangles.iter_mut().for_each(|t| t.vertices = [1; 3]);
    g.spread_deleted();
    assert_eq!((places(&g), g.vertices.len()), (7, 7));
    assert!(g.vertices[3..].iter().all(|v| *v == at[1]));
}

/// Depth first, the edges in turn; transitions are not followed.
#[test]
fn piece_order() {
    let g = sheet();
    let all = g.piece(0);
    assert_eq!((all[0], all.iter().copied().collect::<std::collections::BTreeSet<_>>().len()), (0, g.triangles.len()));
    let first = (0..3).find_map(|e| usize::try_from(g.triangles[0].edges[e]).ok()).unwrap();
    assert_eq!(all[1], first);
}

#[test]
fn vertices_merge() {
    use crate::navmesh::mesh::MeshError;
    // The middle one into its western neighbour: the two triangles between them go, their neighbours meet.
    let mut g = sheet();
    let mid = g.triangles.iter().filter(|t| t.vertices.contains(&4) && t.vertices.contains(&3)).count();
    assert_eq!(g.between(&[3, 4]).len(), mid);
    g.merge(3, &[4]).unwrap();
    sound(&g);
    assert_eq!(g.vertices[3], [0.0, 100.0, 0.0], "the first one stays in its place");
    assert_eq!(g.triangles.iter().filter(|t| !g.degenerate(t)).count(), 8 - mid);
    assert!(g.triangles.iter().filter(|t| !g.degenerate(t)).all(|t| !t.vertices.contains(&4)));
    // Every inner edge still has both sides: the border is that of the whole square.
    let free: usize = (0..8).map(|t| (0..3).filter(|e| g.is_free(t, *e)).count()).sum();
    assert_eq!(free, 8);
    assert_eq!(g.loose(), [4].into());
    g.drop_vertices(&[4, 5].into());
    assert_eq!(g.vertices.len(), 8, "a vertex in use stays");
    sound(&g);
    // Two pieces are sewn together by merging the ends of their edges.
    let mut g = square();
    g.clear_link(1, 1);
    let v = [[8292.0, -12288.0, 0.0], [8392.0, -12288.0, 0.0], [8292.0, -12188.0, 0.0]].map(|p| g.add_vertex(p).unwrap());
    let t = g.add_triangle(v).unwrap();
    g.merge(1, &[usize::from(v[0])]).unwrap();
    assert!(g.is_free(0, 1));
    g.merge(2, &[usize::from(v[2])]).unwrap();
    assert_eq!(g.across(0, 1), Some((t, 2)));
    sound(&g);
    // Across the sheet: triangles would flip, nothing changes.
    let mut g = sheet();
    let before = g.clone();
    assert!(matches!(g.merge(8, &[0]), Err(MeshError::Flipped(_) | MeshError::EdgeTaken(_))));
    assert_eq!(g, before);
}

#[test]
fn edge_turns() {
    use crate::navmesh::mesh::MeshError;
    let mut g = sheet();
    // The diagonal 0–4 of the first square with neighbours on the outer sides.
    let e = (0..3).find(|e| g.across(0, *e).is_some_and(|x| x.0 == 1)).unwrap();
    g.triangles[0].flags = tri_flags::PREFERRED | tri_flags::WATER | tri_flags::FOUND;
    g.triangles[1].flags = tri_flags::WATER;
    let before = g.clone();
    assert_eq!(g.swap_edge(0, e), Ok(1));
    sound(&g);
    let mut ends = [g.triangles[0].vertices[1], g.triangles[0].vertices[2]];
    ends.sort();
    assert_eq!((ends, g.across(0, 1)), ([1, 3], Some((1, 2))));
    assert_eq!(g.triangles[0].flags, tri_flags::WATER | tri_flags::FOUND, "a flag of one of the two goes");
    // Twice more round: the same quadrangle.
    g.swap_edge(0, 1).unwrap();
    sound(&g);
    let corners = |g: &Geometry, t: usize| std::collections::BTreeSet::from(g.triangles[t].vertices);
    let two = |g: &Geometry| std::collections::BTreeSet::from([corners(g, 0), corners(g, 1)]);
    assert_eq!(two(&g), two(&before));
    // A border edge, an edge with a corner that goes inwards.
    let free = (0..3).find(|e| g.is_free(0, *e)).map(|e| (0, e)).or_else(|| (0..3).find(|e| g.is_free(1, *e)).map(|e| (1, e))).unwrap();
    assert_eq!(g.swap_edge(free.0, free.1), Err(MeshError::NotShared));
    let mut g = square();
    g.clear_link(1, 1);
    g.vertices[0] = [8252.0, -12228.0, 0.0];
    sound(&g);
    let before = g.clone();
    assert_eq!(g.swap_edge(0, 2), Err(MeshError::NotConvex));
    assert_eq!(g, before);
}
