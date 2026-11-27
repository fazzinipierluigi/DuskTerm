//! Split tree behavior.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::float_cmp,
    clippy::assert_is_empty
)]

use dt_ui::split::{Axis, Direction, DropZone, Node, Rect, Shape, SplitTree, drop_zone};

fn rect(tree: &SplitTree<u32>, id: u64) -> Rect {
    tree.layout()
        .into_iter()
        .find(|(pane, _)| *pane == id)
        .unwrap()
        .1
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.001
}

#[test]
fn split_nests_without_limit() {
    let mut tree = SplitTree::new(0);
    for n in 1..=40 {
        let target = tree.focused().unwrap();
        let direction = if n % 2 == 0 {
            Direction::Down
        } else {
            Direction::Right
        };
        tree.split(target, direction, n).unwrap();
    }
    assert_eq!(tree.len(), 41);
    let area: f32 = tree.layout().iter().map(|(_, r)| r.w * r.h).sum();
    assert!(near(area, 1.0), "{area}");
}

#[test]
fn split_left_goes_before_target() {
    let mut tree = SplitTree::new(1);
    let first = tree.focused().unwrap();
    let left = tree.split(first, Direction::Left, 2).unwrap();
    assert!(rect(&tree, left).x < rect(&tree, first).x);
    assert_eq!(tree.focused(), Some(left));
}

#[test]
fn same_axis_split_adds_sibling() {
    let mut tree = SplitTree::new(1);
    let a = tree.focused().unwrap();
    let b = tree.split(a, Direction::Right, 2).unwrap();
    let c = tree.split(b, Direction::Right, 3).unwrap();
    assert!(near(rect(&tree, a).w, 0.5));
    assert!(near(rect(&tree, b).w, 0.25));
    assert!(near(rect(&tree, c).w, 0.25));
}

#[test]
fn close_collapses_parent() {
    let mut tree = SplitTree::new(1);
    let a = tree.focused().unwrap();
    let b = tree.split(a, Direction::Right, 2).unwrap();
    let c = tree.split(b, Direction::Down, 3).unwrap();
    assert_eq!(tree.close(c), Some(3));
    assert_eq!(tree.len(), 2);
    assert!(near(rect(&tree, b).h, 1.0));
    assert_eq!(tree.focused(), Some(b));
}

#[test]
fn close_unknown_pane_changes_nothing() {
    let mut tree = SplitTree::new(1);
    assert_eq!(tree.close(999), None);
    assert_eq!(tree.len(), 1);
}

#[test]
fn close_last_returns_empty() {
    let mut tree = SplitTree::new(1);
    let a = tree.focused().unwrap();
    assert_eq!(tree.close(a), Some(1));
    assert!(tree.is_empty());
    assert_eq!(tree.focused(), None);
    assert!(tree.layout().is_empty());
}

#[test]
fn directional_focus() {
    let mut tree = SplitTree::new(1);
    let a = tree.focused().unwrap();
    let b = tree.split(a, Direction::Right, 2).unwrap();
    let c = tree.split(b, Direction::Down, 3).unwrap();
    assert!(tree.focus_direction(Direction::Up));
    assert_eq!(tree.focused(), Some(b));
    assert!(tree.focus_direction(Direction::Left));
    assert_eq!(tree.focused(), Some(a));
    assert!(!tree.focus_direction(Direction::Left));
    assert_eq!(tree.focused(), Some(a));
    tree.focus(c);
    assert!(tree.focus_direction(Direction::Left));
    assert_eq!(tree.focused(), Some(a));
}

#[test]
fn focus_cycles_in_order() {
    let mut tree = SplitTree::new(1);
    let a = tree.focused().unwrap();
    let b = tree.split(a, Direction::Right, 2).unwrap();
    tree.focus_next();
    assert_eq!(tree.focused(), Some(a));
    tree.focus_previous();
    assert_eq!(tree.focused(), Some(b));
}

#[test]
fn resize_clamps() {
    let mut tree = SplitTree::new(1);
    let a = tree.focused().unwrap();
    let b = tree.split(a, Direction::Right, 2).unwrap();
    assert!(tree.resize(a, Direction::Right, 0.1));
    assert!(near(rect(&tree, a).w, 0.6));
    assert!(near(rect(&tree, b).w, 0.4));
    tree.resize(a, Direction::Right, 5.0);
    assert!(rect(&tree, b).w >= 0.049);
    assert!(near(rect(&tree, a).w + rect(&tree, b).w, 1.0));
    assert!(!tree.resize(a, Direction::Down, 0.1));
}

#[test]
fn maximize_toggle() {
    let mut tree = SplitTree::new(1);
    let a = tree.focused().unwrap();
    let b = tree.split(a, Direction::Right, 2).unwrap();
    tree.toggle_maximize();
    assert_eq!(tree.maximized(), Some(b));
    assert_eq!(tree.visible_layout().len(), 1);
    assert!(near(tree.visible_layout()[0].1.w, 1.0));
    tree.toggle_maximize();
    assert_eq!(tree.maximized(), None);
    tree.toggle_maximize();
    tree.close(b);
    assert_eq!(tree.maximized(), None);
    assert_eq!(tree.visible_layout().len(), 1);
}

#[test]
fn resize_extent_is_enclosing_split() {
    let mut tree = SplitTree::new(1);
    let a = tree.focused().unwrap();
    let b = tree.split(a, Direction::Right, 2).unwrap();
    let c = tree.split(b, Direction::Down, 3).unwrap();
    assert!(near(tree.resize_extent(a, Direction::Right).unwrap(), 1.0));
    assert!(near(tree.resize_extent(b, Direction::Down).unwrap(), 1.0));
    assert!(near(tree.resize_extent(c, Direction::Left).unwrap(), 1.0));
    let d = tree.split(c, Direction::Right, 4).unwrap();
    assert!(near(tree.resize_extent(d, Direction::Left).unwrap(), 0.5));
    assert_eq!(tree.resize_extent(a, Direction::Left), None);
    assert_eq!(tree.resize_extent(999, Direction::Right), None);
}

#[test]
fn a_shape_decided_elsewhere_becomes_a_tree() {
    let mut tree = SplitTree::new(1u32);
    tree.split(1, Direction::Right, 2);
    // The values come out, the tree is left empty, and a new shape takes them back.
    let mut values = tree.take_values();
    values.sort_unstable();
    assert_eq!(values, [1, 2]);
    assert!(tree.is_empty());
    let shape = Shape::Split {
        axis: Axis::Horizontal,
        ratios: vec![3.0, 1.0],
        children: vec![
            Shape::Leaf(2),
            Shape::Split {
                axis: Axis::Vertical,
                ratios: vec![1.0, 1.0],
                children: vec![Shape::Leaf(1), Shape::Leaf(7)],
            },
        ],
    };
    let tree = SplitTree::from_shape(shape, |value| *value == 7).unwrap();
    let layout = tree.layout();
    assert_eq!(layout.len(), 3);
    assert!(near(layout[0].1.w, 0.75));
    assert!(near(layout[2].1.h, 0.5));
    assert_eq!(tree.get(tree.focused().unwrap()), Some(&7));
    // A split of one child is not a split.
    let bad = Shape::Split {
        axis: Axis::Vertical,
        ratios: vec![1.0],
        children: vec![Shape::Leaf(1u32)],
    };
    assert!(SplitTree::from_shape(bad, |_| false).is_none());
}

#[test]
fn a_split_from_any_pane_lands_next_to_it() {
    let mut tree = SplitTree::new(1);
    let a = tree.focused().unwrap();
    let b = tree.split(a, Direction::Right, 2).unwrap();
    // `a` is not focused: its own split still goes beside it, not beside `b`.
    let c = tree.split(a, Direction::Down, 3).unwrap();
    assert_eq!(tree.focused(), Some(c));
    let (ra, rb, rc) = (rect(&tree, a), rect(&tree, b), rect(&tree, c));
    assert!(near(ra.x, 0.0) && near(rc.x, 0.0) && near(rc.y, ra.y + ra.h));
    assert!(near(rb.x, 0.5) && near(rb.h, 1.0));
}

#[test]
fn maximize_any_pane_and_restore_the_exact_layout() {
    let mut tree = SplitTree::new(1);
    let a = tree.focused().unwrap();
    let b = tree.split(a, Direction::Right, 2).unwrap();
    let c = tree.split(b, Direction::Down, 3).unwrap();
    tree.resize(a, Direction::Right, 0.2);
    tree.resize(c, Direction::Up, 0.1);
    let before = tree.layout();
    // The pane maximized is the one asked for, not the focused one, and it takes the focus.
    assert!(tree.maximize(a));
    assert_eq!(tree.maximized(), Some(a));
    assert_eq!(tree.focused(), Some(a));
    assert_eq!(
        tree.visible_layout(),
        vec![(
            a,
            Rect {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0
            }
        )]
    );
    // The same pane again restores every pane at its old size.
    assert!(tree.maximize(a));
    assert_eq!(tree.maximized(), None);
    assert_eq!(tree.layout(), before);
    assert_eq!(tree.visible_layout(), before);
    // An unknown pane changes nothing.
    assert!(!tree.maximize(99));
    assert_eq!(tree.maximized(), None);
}

/// Every split has two or more children, no child splits along its parent's axis, and ratios
/// sum to one.
fn assert_normalized(tree: &SplitTree<u32>) {
    fn walk(node: &Node<u32>, parent: Option<Axis>) {
        if let Node::Split {
            axis,
            ratios,
            children,
        } = node
        {
            assert!(children.len() >= 2, "a split of {} child", children.len());
            assert_eq!(ratios.len(), children.len());
            assert!(near(ratios.iter().sum(), 1.0), "{ratios:?}");
            assert_ne!(Some(*axis), parent, "a split inside a split of its axis");
            for child in children {
                walk(child, Some(*axis));
            }
        }
    }
    if let Some(root) = tree.root() {
        walk(root, None);
    }
    let area: f32 = tree.layout().iter().map(|(_, r)| r.w * r.h).sum();
    assert!(near(area, 1.0), "{area}");
}

/// Three panes side by side: a | b | c.
fn three_columns() -> (SplitTree<u32>, u64, u64, u64) {
    let mut tree = SplitTree::new(1);
    let a = tree.focused().unwrap();
    let b = tree.split(a, Direction::Right, 2).unwrap();
    let c = tree.split(b, Direction::Right, 3).unwrap();
    (tree, a, b, c)
}

#[test]
fn a_pane_docks_on_each_side_of_another() {
    for side in [
        Direction::Left,
        Direction::Right,
        Direction::Up,
        Direction::Down,
    ] {
        let (mut tree, a, _, c) = three_columns();
        tree.focus(c);
        assert!(tree.dock(a, c, side), "{side:?}");
        assert_normalized(&tree);
        assert_eq!(tree.len(), 3);
        // The moved pane keeps its id and value, and takes the focus.
        assert_eq!(tree.get(a), Some(&1));
        assert_eq!(tree.focused(), Some(a));
        let (moved, target) = (rect(&tree, a), rect(&tree, c));
        // It takes half of its target, on the side it was dropped on.
        match side {
            Direction::Left | Direction::Right => {
                assert!(near(moved.w, target.w) && near(moved.h, target.h));
                assert!(near(moved.y, target.y));
                assert_eq!(moved.x < target.x, side == Direction::Left, "{side:?}");
                // Side by side, touching.
                let (first, second) = if moved.x < target.x {
                    (moved, target)
                } else {
                    (target, moved)
                };
                assert!(near(first.x + first.w, second.x));
            }
            Direction::Up | Direction::Down => {
                assert!(near(moved.w, target.w) && near(moved.h, 0.5) && near(target.h, 0.5));
                assert!(near(moved.x, target.x));
                assert_eq!(moved.y < target.y, side == Direction::Up, "{side:?}");
            }
        }
    }
}

#[test]
fn docking_beside_a_sibling_reorders_the_split() {
    let (mut tree, a, b, c) = three_columns();
    // a | b | c, a dropped right of c: b | c | a, still one split of three.
    assert!(tree.dock(a, c, Direction::Right));
    assert_normalized(&tree);
    let order: Vec<f32> = [b, c, a].iter().map(|id| rect(&tree, *id).x).collect();
    assert!(order[0] < order[1] && order[1] < order[2], "{order:?}");
    assert!(near(rect(&tree, a).h, 1.0) && near(rect(&tree, b).h, 1.0));
    match tree.root().unwrap() {
        Node::Split { children, .. } => assert_eq!(children.len(), 3),
        Node::Leaf { .. } => panic!("a leaf root"),
    }
}

#[test]
fn moving_out_of_a_split_leaves_no_single_child_split() {
    // a | (b / c): c moved left of a leaves b alone on the right, not a split of one.
    let mut tree = SplitTree::new(1);
    let a = tree.focused().unwrap();
    let b = tree.split(a, Direction::Right, 2).unwrap();
    let c = tree.split(b, Direction::Down, 3).unwrap();
    assert!(tree.dock(c, a, Direction::Left));
    assert_normalized(&tree);
    assert!(near(rect(&tree, b).h, 1.0));
    assert!(rect(&tree, c).x < rect(&tree, a).x);
    // (a / b) | c with d under c, then c moved under a: the vertical splits do not nest.
    let mut tree = SplitTree::new(1);
    let a = tree.focused().unwrap();
    let c = tree.split(a, Direction::Right, 3).unwrap();
    let b = tree.split(a, Direction::Down, 2).unwrap();
    let d = tree.split(c, Direction::Down, 4).unwrap();
    assert!(tree.dock(c, b, Direction::Down));
    assert_normalized(&tree);
    assert!(near(rect(&tree, d).h, 1.0));
    assert!(rect(&tree, c).y > rect(&tree, b).y);
}

#[test]
fn dropping_on_the_center_swaps_two_panes() {
    let mut tree = SplitTree::new(1);
    let a = tree.focused().unwrap();
    let b = tree.split(a, Direction::Right, 2).unwrap();
    let c = tree.split(b, Direction::Down, 3).unwrap();
    tree.resize(a, Direction::Right, 0.2);
    let (ra, rc) = (rect(&tree, a), rect(&tree, c));
    assert!(tree.swap(a, c));
    assert_normalized(&tree);
    // Each pane takes the other's place and size, its value with it.
    assert_eq!(rect(&tree, a), rc);
    assert_eq!(rect(&tree, c), ra);
    assert_eq!(tree.get(a), Some(&1));
    assert_eq!(tree.get(c), Some(&3));
    assert_eq!(tree.focused(), Some(a));
}

#[test]
fn dropping_a_pane_on_itself_changes_nothing() {
    let (mut tree, a, b, _) = three_columns();
    tree.resize(a, Direction::Right, 0.1);
    let before = tree.layout();
    let focused = tree.focused();
    for zone in [
        DropZone::Center,
        DropZone::Edge(Direction::Left),
        DropZone::Edge(Direction::Down),
    ] {
        assert!(!tree.move_pane(a, a, zone));
    }
    assert!(!tree.dock(b, b, Direction::Up));
    assert!(!tree.swap(b, b));
    // Unknown panes neither.
    assert!(!tree.dock(99, a, Direction::Up));
    assert!(!tree.dock(a, 99, Direction::Up));
    assert!(!tree.swap(a, 99));
    assert_eq!(tree.layout(), before);
    assert_eq!(tree.focused(), focused);
}

#[test]
fn a_move_restores_a_maximized_tab() {
    let (mut tree, a, b, _) = three_columns();
    tree.maximize(b);
    assert!(tree.move_pane(a, b, DropZone::Edge(Direction::Down)));
    assert_eq!(tree.maximized(), None);
    assert_eq!(tree.visible_layout().len(), 3);
}

#[test]
fn the_drop_zone_follows_the_pointer_inside_the_pane() {
    // The middle is the swap zone; around it, the nearest edge docks.
    assert_eq!(drop_zone(0.5, 0.5), DropZone::Center);
    assert_eq!(drop_zone(0.35, 0.65), DropZone::Center);
    assert_eq!(drop_zone(0.05, 0.5), DropZone::Edge(Direction::Left));
    assert_eq!(drop_zone(0.95, 0.4), DropZone::Edge(Direction::Right));
    assert_eq!(drop_zone(0.5, 0.1), DropZone::Edge(Direction::Up));
    assert_eq!(drop_zone(0.6, 0.9), DropZone::Edge(Direction::Down));
    // In a corner the nearer edge wins.
    assert_eq!(drop_zone(0.1, 0.02), DropZone::Edge(Direction::Up));
    assert_eq!(drop_zone(0.02, 0.1), DropZone::Edge(Direction::Left));
    // Outside the pane, clamped to it.
    assert_eq!(drop_zone(-1.0, 0.5), DropZone::Edge(Direction::Left));
}

#[test]
fn the_drop_zone_highlight_covers_the_half_it_docks_to() {
    let pane = Rect {
        x: 0.5,
        y: 0.0,
        w: 0.5,
        h: 1.0,
    };
    assert_eq!(DropZone::Center.area(pane), pane);
    assert_eq!(
        DropZone::Edge(Direction::Left).area(pane),
        Rect {
            x: 0.5,
            y: 0.0,
            w: 0.25,
            h: 1.0
        }
    );
    assert_eq!(
        DropZone::Edge(Direction::Down).area(pane),
        Rect {
            x: 0.5,
            y: 0.5,
            w: 0.5,
            h: 0.5
        }
    );
}

#[test]
fn fold_layout_combines_the_tree_bottom_up() {
    let mut tree = SplitTree::new(1u32);
    let first = tree.ids()[0];
    let second = tree.split(first, Direction::Right, 2).unwrap();
    tree.split(second, Direction::Down, 3).unwrap();
    // Leaves as their values, splits as "axis(children)".
    let text = tree.fold_layout(
        &mut |value: &u32| value.to_string(),
        &mut |axis, children: Vec<String>| {
            let name = if axis == Axis::Horizontal { "h" } else { "v" };
            format!("{name}({})", children.join(","))
        },
    );
    assert_eq!(text.as_deref(), Some("h(1,v(2,3))"));
}
