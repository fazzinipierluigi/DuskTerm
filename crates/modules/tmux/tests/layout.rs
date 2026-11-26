//! tmux layout strings become split trees.
#![allow(clippy::unwrap_used)]

use dt_mod_tmux::TmuxError;
use dt_mod_tmux::layout::{LayoutNode, checksum, parse_layout};

#[test]
fn layout_string_becomes_tree() {
    // The task brief wrote this layout with checksum `b25d`; tmux's checksum of the body is
    // `020a`, so `b25d` is the wrong-checksum case below.
    let body = "80x24,0,0{40x24,0,0,1,39x24,41,0,2}";
    assert_eq!(checksum(body), 0x020a);
    let tree = parse_layout(&format!("020a,{body}")).unwrap();
    assert_eq!(
        tree,
        LayoutNode::Split {
            vertical: true,
            children: vec![
                (
                    LayoutNode::Pane {
                        id: 1,
                        cols: 40,
                        rows: 24
                    },
                    40
                ),
                (
                    LayoutNode::Pane {
                        id: 2,
                        cols: 39,
                        rows: 24
                    },
                    39
                ),
            ],
        }
    );
    assert!(matches!(
        parse_layout(&format!("b25d,{body}")),
        Err(TmuxError::Checksum)
    ));
    // Layouts tmux sent: one pane; nested top-bottom inside left-right.
    assert_eq!(
        parse_layout("b25f,80x24,0,0,2").unwrap(),
        LayoutNode::Pane {
            id: 2,
            cols: 80,
            rows: 24
        }
    );
    let nested = "120x40,0,0{60x40,0,0[60x20,0,0,0,60x19,0,21,3],59x40,61,0,1}";
    let tree = parse_layout(&format!("{:04x},{nested}", checksum(nested))).unwrap();
    let LayoutNode::Split { vertical, children } = &tree else {
        panic!("{tree:?}")
    };
    assert!(*vertical);
    assert_eq!(children[0].1, 60);
    assert!(matches!(
        &children[0].0,
        LayoutNode::Split { vertical: false, children } if children.len() == 2 && children[1].1 == 19
    ));
    assert_eq!(tree.panes(), vec![0, 3, 1]);
}

#[test]
fn bad_layouts_are_errors() {
    for body in [
        "",
        "80x24",
        "80x24,0,0{",
        "80x24,0,0{40x24,0,0,1}",
        "80x24,0,0{40x24,0,0,1,39x24,41,0,2",
        "80x24,0,0,1,extra",
        "axb,0,0,1",
        "80x24,0,0[40x24,0,0,1,39x24,41,0,2}",
    ] {
        let layout = format!("{:04x},{body}", checksum(body));
        assert!(parse_layout(&layout).is_err(), "{layout}");
    }
    assert!(parse_layout("zz").is_err());
    // Deep nesting is refused instead of recursing without end.
    let mut deep = String::from("1x1,0,0,1");
    for _ in 0..200 {
        deep = format!("1x1,0,0{{{deep},1x1,0,0,2}}");
    }
    assert!(parse_layout(&format!("{:04x},{deep}", checksum(&deep))).is_err());
}
