//! Nested split layout.

use crate::session::{LayoutNode, PaneState};
use serde::{Deserialize, Serialize};

/// Stable pane identifier.
pub type PaneId = u64;

const MIN_RATIO: f32 = 0.05;
const EDGE_EPSILON: f32 = 0.0005;

/// Layout axis. `Horizontal` places children side by side.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    Horizontal,
    Vertical,
}

/// Direction of a split, focus move or resize.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Direction {
    const fn axis(self) -> Axis {
        match self {
            Self::Left | Self::Right => Axis::Horizontal,
            Self::Up | Self::Down => Axis::Vertical,
        }
    }

    const fn is_before(self) -> bool {
        matches!(self, Self::Left | Self::Up)
    }
}

/// A normalized rectangle inside the tab area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    const FULL: Self = Self {
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
    };
}

/// Where a pane dragged over another lands: docked on one of its sides, or swapped with it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DropZone {
    Edge(Direction),
    Center,
}

/// How far from an edge, as a share of the pane, the pointer still docks to that edge.
const EDGE_ZONE: f32 = 0.25;

impl DropZone {
    /// The part of `pane` the dropped pane would take, to highlight while dragging: the half on
    /// its side, or the whole pane for a swap.
    #[must_use]
    pub fn area(self, pane: Rect) -> Rect {
        let (half_w, half_h) = (pane.w * 0.5, pane.h * 0.5);
        match self {
            Self::Center => pane,
            Self::Edge(Direction::Left) => Rect { w: half_w, ..pane },
            Self::Edge(Direction::Right) => Rect {
                x: pane.x + half_w,
                w: half_w,
                ..pane
            },
            Self::Edge(Direction::Up) => Rect { h: half_h, ..pane },
            Self::Edge(Direction::Down) => Rect {
                y: pane.y + half_h,
                h: half_h,
                ..pane
            },
        }
    }
}

/// The drop zone under the pointer at (`x`, `y`), as shares of the target pane's width and
/// height: the nearest edge within a quarter of the pane, else the center.
#[must_use]
pub fn drop_zone(x: f32, y: f32) -> DropZone {
    let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
    let edges = [
        (x, Direction::Left),
        (1.0 - x, Direction::Right),
        (y, Direction::Up),
        (1.0 - y, Direction::Down),
    ];
    let mut nearest = edges[0];
    for edge in &edges[1..] {
        if edge.0 < nearest.0 {
            nearest = *edge;
        }
    }
    if nearest.0 < EDGE_ZONE {
        DropZone::Edge(nearest.1)
    } else {
        DropZone::Center
    }
}

/// A layout node.
#[derive(Clone, Debug)]
pub enum Node<T> {
    Leaf {
        id: PaneId,
        value: T,
    },
    Split {
        axis: Axis,
        ratios: Vec<f32>,
        children: Vec<Self>,
    },
}

impl<T> Node<T> {
    fn contains(&self, target: PaneId) -> bool {
        match self {
            Self::Leaf { id, .. } => *id == target,
            Self::Split { children, .. } => children.iter().any(|child| child.contains(target)),
        }
    }

    fn collect(&self, area: Rect, out: &mut Vec<(PaneId, Rect)>) {
        match self {
            Self::Leaf { id, .. } => out.push((*id, area)),
            Self::Split {
                axis,
                ratios,
                children,
            } => {
                let mut offset = 0.0;
                for (child, ratio) in children.iter().zip(ratios) {
                    let part = match axis {
                        Axis::Horizontal => Rect {
                            x: area.x + offset * area.w,
                            w: area.w * ratio,
                            ..area
                        },
                        Axis::Vertical => Rect {
                            y: area.y + offset * area.h,
                            h: area.h * ratio,
                            ..area
                        },
                    };
                    child.collect(part, out);
                    offset += ratio;
                }
            }
        }
    }

    fn find(&self, target: PaneId) -> Option<&T> {
        match self {
            Self::Leaf { id, value } => (*id == target).then_some(value),
            Self::Split { children, .. } => children.iter().find_map(|child| child.find(target)),
        }
    }

    fn find_mut(&mut self, target: PaneId) -> Option<&mut T> {
        match self {
            Self::Leaf { id, value } => (*id == target).then_some(value),
            Self::Split { children, .. } => {
                children.iter_mut().find_map(|child| child.find_mut(target))
            }
        }
    }
}

fn insert<T>(
    node: &mut Node<T>,
    target: PaneId,
    axis: Axis,
    before: bool,
    leaf: &mut Option<Node<T>>,
) -> bool {
    match node {
        Node::Leaf { id, .. } => {
            if *id != target {
                return false;
            }
            let Some(new) = leaf.take() else { return false };
            let old = std::mem::replace(
                node,
                Node::Split {
                    axis,
                    ratios: vec![0.5, 0.5],
                    children: Vec::new(),
                },
            );
            if let Node::Split { children, .. } = node {
                if before {
                    children.extend([new, old]);
                } else {
                    children.extend([old, new]);
                }
            }
            true
        }
        Node::Split {
            axis: own,
            ratios,
            children,
        } => {
            let Some(index) = children.iter().position(|child| child.contains(target)) else {
                return false;
            };
            if *own == axis && matches!(children[index], Node::Leaf { .. }) {
                let Some(new) = leaf.take() else { return false };
                let half = ratios[index] / 2.0;
                ratios[index] = half;
                let at = if before { index } else { index + 1 };
                ratios.insert(at, half);
                children.insert(at, new);
                true
            } else {
                insert(&mut children[index], target, axis, before, leaf)
            }
        }
    }
}

fn remove<T>(node: Node<T>, target: PaneId) -> (Option<Node<T>>, Option<T>) {
    match node {
        Node::Leaf { id, value } if id == target => (None, Some(value)),
        leaf @ Node::Leaf { .. } => (Some(leaf), None),
        Node::Split {
            axis,
            mut ratios,
            mut children,
        } => {
            let Some(index) = children.iter().position(|child| child.contains(target)) else {
                return (
                    Some(Node::Split {
                        axis,
                        ratios,
                        children,
                    }),
                    None,
                );
            };
            let child = children.remove(index);
            let ratio = ratios.remove(index);
            let (kept, value) = remove(child, target);
            if let Some(kept) = kept {
                children.insert(index, kept);
                ratios.insert(index, ratio);
            } else if let Some(neighbor) =
                ratios.get_mut(index.min(children.len().saturating_sub(1)))
            {
                *neighbor += ratio;
            }
            if children.len() == 1 {
                (children.pop(), value)
            } else {
                (
                    Some(Node::Split {
                        axis,
                        ratios,
                        children,
                    }),
                    value,
                )
            }
        }
    }
}

/// Splices every child split that runs along its parent's axis into the parent, so moves never
/// pile up nested splits of one axis. Rectangles stay the same.
fn flatten<T>(node: &mut Node<T>) {
    let Node::Split {
        axis,
        ratios,
        children,
    } = node
    else {
        return;
    };
    let mut flat_ratios = Vec::with_capacity(ratios.len());
    let mut flat_children = Vec::with_capacity(children.len());
    for (mut child, ratio) in std::mem::take(children).into_iter().zip(ratios.iter()) {
        flatten(&mut child);
        match child {
            Node::Split {
                axis: inner,
                ratios: inner_ratios,
                children: inner_children,
            } if inner == *axis => {
                flat_ratios.extend(inner_ratios.iter().map(|share| share * ratio));
                flat_children.extend(inner_children);
            }
            other => {
                flat_ratios.push(*ratio);
                flat_children.push(other);
            }
        }
    }
    *ratios = flat_ratios;
    *children = flat_children;
}

/// Every leaf of the tree, in layout order, each borrowed on its own.
fn leaves_mut<'a, T>(node: &'a mut Node<T>, out: &mut Vec<&'a mut Node<T>>) {
    match node {
        Node::Leaf { .. } => out.push(node),
        Node::Split { children, .. } => {
            for child in children {
                leaves_mut(child, out);
            }
        }
    }
}

enum Resize {
    NotFound,
    Pending,
    Done(bool),
}

fn resize_node<T>(node: &mut Node<T>, target: PaneId, direction: Direction, delta: f32) -> Resize {
    match node {
        Node::Leaf { id, .. } => {
            if *id == target {
                Resize::Pending
            } else {
                Resize::NotFound
            }
        }
        Node::Split {
            axis,
            ratios,
            children,
        } => {
            for index in 0..children.len() {
                match resize_node(&mut children[index], target, direction, delta) {
                    Resize::NotFound => {}
                    Resize::Done(changed) => return Resize::Done(changed),
                    Resize::Pending => {
                        if *axis != direction.axis() {
                            return Resize::Pending;
                        }
                        let neighbor = if direction.is_before() {
                            index.checked_sub(1)
                        } else {
                            Some(index + 1)
                        };
                        let Some(neighbor) = neighbor.filter(|&other| other < ratios.len()) else {
                            return Resize::Pending;
                        };
                        let amount = delta
                            .min(ratios[neighbor] - MIN_RATIO)
                            .max(MIN_RATIO - ratios[index]);
                        ratios[index] += amount;
                        ratios[neighbor] -= amount;
                        return Resize::Done(amount.abs() > f32::EPSILON);
                    }
                }
            }
            Resize::NotFound
        }
    }
}

enum Extent {
    NotFound,
    Pending,
    Found(f32),
}

fn extent_of<T>(node: &Node<T>, target: PaneId, direction: Direction, area: Rect) -> Extent {
    match node {
        Node::Leaf { id, .. } => {
            if *id == target {
                Extent::Pending
            } else {
                Extent::NotFound
            }
        }
        Node::Split {
            axis,
            ratios,
            children,
        } => {
            let mut offset = 0.0;
            for (index, (child, ratio)) in children.iter().zip(ratios).enumerate() {
                let part = match axis {
                    Axis::Horizontal => Rect {
                        x: area.x + offset * area.w,
                        w: area.w * ratio,
                        ..area
                    },
                    Axis::Vertical => Rect {
                        y: area.y + offset * area.h,
                        h: area.h * ratio,
                        ..area
                    },
                };
                match extent_of(child, target, direction, part) {
                    Extent::NotFound => {}
                    Extent::Found(extent) => return Extent::Found(extent),
                    Extent::Pending => {
                        let has_neighbor = if direction.is_before() {
                            index > 0
                        } else {
                            index + 1 < children.len()
                        };
                        if *axis == direction.axis() && has_neighbor {
                            return Extent::Found(match axis {
                                Axis::Horizontal => area.w,
                                Axis::Vertical => area.h,
                            });
                        }
                        return Extent::Pending;
                    }
                }
                offset += ratio;
            }
            Extent::NotFound
        }
    }
}

#[allow(clippy::cast_precision_loss, reason = "split child counts are small")]
fn clean_ratios(ratios: &[f32], count: usize) -> Vec<f32> {
    let valid =
        ratios.len() == count && ratios.iter().all(|ratio| ratio.is_finite() && *ratio > 0.0);
    if !valid {
        return vec![1.0 / count as f32; count];
    }
    let total: f32 = ratios.iter().sum();
    ratios.iter().map(|ratio| ratio / total).collect()
}

/// A layout decided outside the tree, such as a tmux window's: leaves hold their values, ratios
/// need not sum to one.
#[derive(Clone, Debug)]
pub enum Shape<T> {
    Leaf(T),
    Split {
        axis: Axis,
        ratios: Vec<f32>,
        children: Vec<Self>,
    },
}

/// A tree of panes with one focused pane.
#[derive(Clone, Debug)]
pub struct SplitTree<T> {
    root: Option<Node<T>>,
    focused: Option<PaneId>,
    maximized: Option<PaneId>,
    next_id: PaneId,
}

impl<T> SplitTree<T> {
    /// Creates a tree with one focused pane.
    pub fn new(value: T) -> Self {
        Self {
            root: Some(Node::Leaf { id: 1, value }),
            focused: Some(1),
            maximized: None,
            next_id: 2,
        }
    }

    #[must_use]
    pub const fn root(&self) -> Option<&Node<T>> {
        self.root.as_ref()
    }

    #[must_use]
    pub const fn focused(&self) -> Option<PaneId> {
        self.focused
    }

    #[must_use]
    pub const fn maximized(&self) -> Option<PaneId> {
        self.maximized
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.root.is_none()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.ids().len()
    }

    /// Pane ids in layout order.
    #[must_use]
    pub fn ids(&self) -> Vec<PaneId> {
        self.layout().into_iter().map(|(id, _)| id).collect()
    }

    /// Position of the focused pane in layout order.
    #[must_use]
    pub fn focused_index(&self) -> usize {
        self.focused
            .and_then(|focused| self.ids().iter().position(|id| *id == focused))
            .unwrap_or(0)
    }

    #[must_use]
    pub fn get(&self, id: PaneId) -> Option<&T> {
        self.root.as_ref()?.find(id)
    }

    pub fn get_mut(&mut self, id: PaneId) -> Option<&mut T> {
        self.root.as_mut()?.find_mut(id)
    }

    /// Rectangles of all panes.
    #[must_use]
    pub fn layout(&self) -> Vec<(PaneId, Rect)> {
        let mut out = Vec::new();
        if let Some(root) = &self.root {
            root.collect(Rect::FULL, &mut out);
        }
        out
    }

    /// Rectangles to draw, honoring a maximized pane.
    #[must_use]
    pub fn visible_layout(&self) -> Vec<(PaneId, Rect)> {
        match self.maximized {
            Some(id) => vec![(id, Rect::FULL)],
            None => self.layout(),
        }
    }

    /// Splits `target`, focusing the new pane.
    pub fn split(&mut self, target: PaneId, direction: Direction, value: T) -> Option<PaneId> {
        let id = self.next_id;
        let mut leaf = Some(Node::Leaf { id, value });
        if !insert(
            self.root.as_mut()?,
            target,
            direction.axis(),
            direction.is_before(),
            &mut leaf,
        ) {
            return None;
        }
        self.next_id += 1;
        self.focused = Some(id);
        self.maximized = None;
        Some(id)
    }

    /// Closes a pane and moves focus to its neighbor when needed.
    pub fn close(&mut self, id: PaneId) -> Option<T> {
        let order = self.ids();
        let position = order.iter().position(|pane| *pane == id)?;
        let (root, value) = remove(self.root.take()?, id);
        self.root = root;
        if self.maximized == Some(id) {
            self.maximized = None;
        }
        if self.focused == Some(id) {
            let neighbor = position.checked_sub(1).or(Some(position + 1));
            self.focused = neighbor.and_then(|index| order.get(index)).copied();
        }
        value
    }

    /// Focuses a pane if it exists.
    pub fn focus(&mut self, id: PaneId) -> bool {
        if self.get(id).is_none() {
            return false;
        }
        self.focused = Some(id);
        if self.maximized.is_some() {
            self.maximized = Some(id);
        }
        true
    }

    fn focus_offset(&mut self, forward: bool) {
        let order = self.ids();
        if order.is_empty() {
            return;
        }
        let index = self.focused_index();
        let target = if forward {
            (index + 1) % order.len()
        } else {
            (index + order.len() - 1) % order.len()
        };
        self.focus(order[target]);
    }

    pub fn focus_next(&mut self) {
        self.focus_offset(true);
    }

    pub fn focus_previous(&mut self) {
        self.focus_offset(false);
    }

    /// Moves focus to the adjacent pane in a direction.
    pub fn focus_direction(&mut self, direction: Direction) -> bool {
        let layout = self.layout();
        let Some(from) = self
            .focused
            .and_then(|id| layout.iter().find(|(pane, _)| *pane == id))
            .map(|(_, r)| *r)
        else {
            return false;
        };
        let measure = |rect: &Rect| -> Option<(f32, f32)> {
            let (gap, overlap) = match direction {
                Direction::Left => (
                    from.x - (rect.x + rect.w),
                    span(from.y, from.h, rect.y, rect.h),
                ),
                Direction::Right => (
                    rect.x - (from.x + from.w),
                    span(from.y, from.h, rect.y, rect.h),
                ),
                Direction::Up => (
                    from.y - (rect.y + rect.h),
                    span(from.x, from.w, rect.x, rect.w),
                ),
                Direction::Down => (
                    rect.y - (from.y + from.h),
                    span(from.x, from.w, rect.x, rect.w),
                ),
            };
            (gap >= -EDGE_EPSILON && overlap > EDGE_EPSILON).then_some((gap, overlap))
        };
        let mut best: Option<(PaneId, f32, f32)> = None;
        for (id, rect) in &layout {
            if Some(*id) == self.focused {
                continue;
            }
            if let Some((gap, overlap)) = measure(rect) {
                let better = best.is_none_or(|(_, best_gap, best_overlap)| {
                    gap < best_gap - EDGE_EPSILON
                        || ((gap - best_gap).abs() <= EDGE_EPSILON && overlap > best_overlap)
                });
                if better {
                    best = Some((*id, gap, overlap));
                }
            }
        }
        best.is_some_and(|(id, _, _)| self.focus(id))
    }

    /// Moves the pane edge in `direction` by `delta`. Returns whether the layout changed.
    pub fn resize(&mut self, id: PaneId, direction: Direction, delta: f32) -> bool {
        self.root.as_mut().is_some_and(|root| {
            matches!(resize_node(root, id, direction, delta), Resize::Done(true))
        })
    }

    /// Size of the split that a resize of this edge changes, as a fraction of the tab area.
    #[must_use]
    pub fn resize_extent(&self, id: PaneId, direction: Direction) -> Option<f32> {
        match extent_of(self.root.as_ref()?, id, direction, Rect::FULL) {
            Extent::Found(extent) => Some(extent),
            Extent::NotFound | Extent::Pending => None,
        }
    }

    /// Maximizes the focused pane, or restores the layout.
    pub fn toggle_maximize(&mut self) {
        self.maximized = if self.maximized.is_some() {
            None
        } else {
            self.focused
        };
    }

    /// Maximizes pane `id` and focuses it, or restores the layout when `id` is the maximized
    /// pane. The layout itself never changes, so a restore brings every size back. Returns
    /// whether `id` exists.
    pub fn maximize(&mut self, id: PaneId) -> bool {
        if self.get(id).is_none() {
            return false;
        }
        if self.maximized == Some(id) {
            self.maximized = None;
        } else {
            self.focused = Some(id);
            self.maximized = Some(id);
        }
        true
    }

    /// Moves pane `moved` to the `side` of pane `target`, where it takes half of the target's
    /// place; the place it leaves goes to its neighbor, as when it closes. The pane keeps its id
    /// and value and takes the focus. Returns `false`, changing nothing, when `moved` is
    /// `target` or either is missing.
    pub fn dock(&mut self, moved: PaneId, target: PaneId, side: Direction) -> bool {
        if moved == target || self.get(moved).is_none() || self.get(target).is_none() {
            return false;
        }
        let Some(root) = self.root.take() else {
            return false;
        };
        // Both panes exist and differ, so the rest of the tree holds at least `target`.
        let (Some(mut rest), Some(value)) = remove(root, moved) else {
            return false;
        };
        let mut leaf = Some(Node::Leaf { id: moved, value });
        let docked = insert(&mut rest, target, side.axis(), side.is_before(), &mut leaf);
        flatten(&mut rest);
        self.root = Some(rest);
        if docked {
            self.focused = Some(moved);
            self.maximized = None;
        }
        docked
    }

    /// Swaps the places of panes `a` and `b`, each keeping its id, value and the other's size.
    /// `a` takes the focus. Returns `false`, changing nothing, when `a` is `b` or either is
    /// missing.
    pub fn swap(&mut self, a: PaneId, b: PaneId) -> bool {
        if a == b {
            return false;
        }
        let Some(root) = self.root.as_mut() else {
            return false;
        };
        let mut leaves = Vec::new();
        leaves_mut(root, &mut leaves);
        let at = |id: PaneId, leaves: &[&mut Node<T>]| {
            leaves
                .iter()
                .position(|leaf| matches!(leaf, Node::Leaf { id: own, .. } if *own == id))
        };
        let (Some(first), Some(second)) = (at(a, &leaves), at(b, &leaves)) else {
            return false;
        };
        let (low, high) = (first.min(second), first.max(second));
        let (head, tail) = leaves.split_at_mut(high);
        std::mem::swap(&mut *head[low], &mut *tail[0]);
        self.focused = Some(a);
        self.maximized = None;
        true
    }

    /// A drop of pane `moved` on `zone` of pane `target`: [`Self::dock`] on an edge,
    /// [`Self::swap`] at the center.
    pub fn move_pane(&mut self, moved: PaneId, target: PaneId, zone: DropZone) -> bool {
        match zone {
            DropZone::Edge(side) => self.dock(moved, target, side),
            DropZone::Center => self.swap(moved, target),
        }
    }

    /// Combines the tree bottom up: `leaf` maps each pane's value, `split` a split's axis and
    /// its children's results. `None` for an empty tree.
    pub fn fold_layout<R>(
        &self,
        leaf: &mut impl FnMut(&T) -> R,
        split: &mut impl FnMut(Axis, Vec<R>) -> R,
    ) -> Option<R> {
        fn walk<T, R>(
            node: &Node<T>,
            leaf: &mut impl FnMut(&T) -> R,
            split: &mut impl FnMut(Axis, Vec<R>) -> R,
        ) -> R {
            match node {
                Node::Leaf { value, .. } => leaf(value),
                Node::Split { axis, children, .. } => {
                    let parts = children
                        .iter()
                        .map(|child| walk(child, leaf, split))
                        .collect();
                    split(*axis, parts)
                }
            }
        }
        self.root.as_ref().map(|root| walk(root, leaf, split))
    }

    /// Takes every value out in layout order, leaving the tree empty.
    pub fn take_values(&mut self) -> Vec<T> {
        fn drain<T>(node: Node<T>, out: &mut Vec<T>) {
            match node {
                Node::Leaf { value, .. } => out.push(value),
                Node::Split { children, .. } => {
                    for child in children {
                        drain(child, out);
                    }
                }
            }
        }
        let mut out = Vec::new();
        if let Some(root) = self.root.take() {
            drain(root, &mut out);
        }
        self.focused = None;
        self.maximized = None;
        out
    }

    /// Builds a tree with `shape`, focusing the first leaf `focus` accepts (else the first).
    /// Returns `None` when a split has fewer than two children.
    pub fn from_shape(shape: Shape<T>, focus: impl Fn(&T) -> bool) -> Option<Self> {
        fn build<T>(
            shape: Shape<T>,
            next: &mut PaneId,
            focused: &mut Option<PaneId>,
            focus: &impl Fn(&T) -> bool,
        ) -> Option<Node<T>> {
            match shape {
                Shape::Leaf(value) => {
                    let id = *next;
                    *next += 1;
                    if focused.is_none() && focus(&value) {
                        *focused = Some(id);
                    }
                    Some(Node::Leaf { id, value })
                }
                Shape::Split {
                    axis,
                    ratios,
                    children,
                } => {
                    if children.len() < 2 {
                        return None;
                    }
                    let ratios = clean_ratios(&ratios, children.len());
                    let children: Option<Vec<_>> = children
                        .into_iter()
                        .map(|child| build(child, next, focused, focus))
                        .collect();
                    Some(Node::Split {
                        axis,
                        ratios,
                        children: children?,
                    })
                }
            }
        }
        let (mut next, mut focused) = (1, None);
        let root = build(shape, &mut next, &mut focused, &focus)?;
        let mut tree = Self {
            root: Some(root),
            focused,
            maximized: None,
            next_id: next,
        };
        if tree.focused.is_none() {
            tree.focused = tree.ids().first().copied();
        }
        Some(tree)
    }

    /// Exports the layout for session storage.
    pub fn to_layout(&self, mut state: impl FnMut(&T) -> PaneState) -> Option<LayoutNode> {
        fn export<T>(node: &Node<T>, state: &mut impl FnMut(&T) -> PaneState) -> LayoutNode {
            match node {
                Node::Leaf { value, .. } => LayoutNode::Pane { pane: state(value) },
                Node::Split {
                    axis,
                    ratios,
                    children,
                } => LayoutNode::Split {
                    axis: *axis,
                    ratios: ratios.clone(),
                    children: children.iter().map(|child| export(child, state)).collect(),
                },
            }
        }
        self.root.as_ref().map(|root| export(root, &mut state))
    }

    /// Rebuilds a tree from a stored layout. Returns `None` for an invalid layout.
    pub fn from_layout(
        layout: &LayoutNode,
        focused: usize,
        mut value: impl FnMut(&PaneState) -> T,
    ) -> Option<Self> {
        fn build<T>(
            node: &LayoutNode,
            next: &mut PaneId,
            value: &mut impl FnMut(&PaneState) -> T,
        ) -> Option<Node<T>> {
            match node {
                LayoutNode::Pane { pane } => {
                    let id = *next;
                    *next += 1;
                    Some(Node::Leaf {
                        id,
                        value: value(pane),
                    })
                }
                LayoutNode::Split {
                    axis,
                    ratios,
                    children,
                } => {
                    if children.len() < 2 {
                        return None;
                    }
                    let built: Option<Vec<_>> = children
                        .iter()
                        .map(|child| build(child, next, value))
                        .collect();
                    Some(Node::Split {
                        axis: *axis,
                        ratios: clean_ratios(ratios, children.len()),
                        children: built?,
                    })
                }
            }
        }
        if !layout.is_valid() {
            return None;
        }
        let mut next = 1;
        let root = build(layout, &mut next, &mut value)?;
        let mut tree = Self {
            root: Some(root),
            focused: None,
            maximized: None,
            next_id: next,
        };
        let order = tree.ids();
        tree.focused = order.get(focused).or_else(|| order.first()).copied();
        Some(tree)
    }
}

fn span(a: f32, a_len: f32, b: f32, b_len: f32) -> f32 {
    (a + a_len).min(b + b_len) - a.max(b)
}
