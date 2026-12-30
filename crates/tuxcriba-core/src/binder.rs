//! Pure binder tree manipulation: creating, renaming, reordering, indenting,
//! outdenting and removing folders (chapters) and scenes.
//!
//! Every mutating method preserves binder invariants (`validate`) and updates
//! `Project::modified` (`touch`) only when the tree actually changed. Removing
//! nodes guarantees at least one scene remains in the project.

use crate::model::{BinderNode, DocumentNode, FolderNode, Project};

/// Index path from `nodes` into nested `children` vectors leading to the
/// `Vec<BinderNode>` that directly contains `id`. Root siblings have path `[]`.
fn sibling_vec_path(nodes: &[BinderNode], id: &str) -> Option<Vec<usize>> {
    if nodes.iter().any(|n| n.id() == id) {
        return Some(Vec::new());
    }
    for (i, node) in nodes.iter().enumerate() {
        if let BinderNode::Folder(folder) = node {
            if let Some(mut inner) = sibling_vec_path(&folder.children, id) {
                let mut path = vec![i];
                path.append(&mut inner);
                return Some(path);
            }
        }
    }
    None
}

fn children_at_path_mut<'a>(
    nodes: &'a mut Vec<BinderNode>,
    path: &[usize],
) -> Option<&'a mut Vec<BinderNode>> {
    let mut current = nodes;
    for &idx in path {
        let Some(BinderNode::Folder(folder)) = current.get_mut(idx) else {
            return None;
        };
        current = &mut folder.children;
    }
    Some(current)
}

fn find_siblings_mut<'a>(
    nodes: &'a mut Vec<BinderNode>,
    id: &str,
) -> Option<&'a mut Vec<BinderNode>> {
    let path = sibling_vec_path(nodes, id)?;
    children_at_path_mut(nodes, &path)
}

fn folder_path(nodes: &[BinderNode], id: &str) -> Option<Vec<usize>> {
    for (i, node) in nodes.iter().enumerate() {
        if let BinderNode::Folder(folder) = node {
            if folder.id == id {
                return Some(vec![i]);
            }
            if let Some(mut inner) = folder_path(&folder.children, id) {
                let mut path = vec![i];
                path.append(&mut inner);
                return Some(path);
            }
        }
    }
    None
}

fn find_folder_mut<'a>(nodes: &'a mut Vec<BinderNode>, id: &str) -> Option<&'a mut FolderNode> {
    let path = folder_path(nodes, id)?;
    let mut current = nodes;
    for (depth, &idx) in path.iter().enumerate() {
        let Some(BinderNode::Folder(folder)) = current.get_mut(idx) else {
            return None;
        };
        if depth + 1 == path.len() {
            return Some(folder);
        }
        current = &mut folder.children;
    }
    None
}

/// `(sibling_vec_path_to_parent_of_target, index_right_after_target)`.
fn sibling_slot_after<'a>(
    nodes: &'a mut Vec<BinderNode>,
    target_id: &str,
) -> Option<(&'a mut Vec<BinderNode>, usize)> {
    if let Some(pos) = nodes.iter().position(|n| n.id() == target_id) {
        return Some((nodes, pos + 1));
    }
    // Descend iteratively so mutable borrows chain linearly without returning
    // out of loop bodies.
    let path_to_parent = {
        fn parent_vec_path(nodes: &[BinderNode], target_id: &str) -> Option<Vec<usize>> {
            for (i, node) in nodes.iter().enumerate() {
                if let BinderNode::Folder(folder) = node {
                    if folder.children.iter().any(|c| c.id() == target_id) {
                        return Some(vec![i]);
                    }
                    if let Some(mut inner) = parent_vec_path(&folder.children, target_id) {
                        let mut path = vec![i];
                        path.append(&mut inner);
                        return Some(path);
                    }
                }
            }
            None
        }
        parent_vec_path(nodes, target_id)?
    };
    let parent_vec = children_at_path_mut(nodes, &path_to_parent)?;
    let pos = parent_vec.iter().position(|n| n.id() == target_id)?;
    // `parent_vec` here is `folder.children` of the parent folder, which is a
    // `Vec<BinderNode>` — return it directly.
    Some((parent_vec, pos + 1))
}

fn expand_path(nodes: &mut [BinderNode], id: &str, changed: &mut bool) -> bool {
    for node in nodes.iter_mut() {
        if node.id() == id {
            return true;
        }
        if let BinderNode::Folder(folder) = node {
            if expand_path(&mut folder.children, id, changed) {
                if folder.collapsed {
                    folder.collapsed = false;
                    *changed = true;
                }
                return true;
            }
        }
    }
    false
}

impl FolderNode {
    /// All documents in this folder's subtree, in binder order.
    pub fn documents(&self) -> Vec<&DocumentNode> {
        fn walk<'a>(nodes: &'a [BinderNode], out: &mut Vec<&'a DocumentNode>) {
            for node in nodes {
                match node {
                    BinderNode::Document(doc) => out.push(doc),
                    BinderNode::Folder(folder) => walk(&folder.children, out),
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.children, &mut out);
        out
    }
}

impl Project {
    pub fn node(&self, id: &str) -> Option<&BinderNode> {
        fn walk<'a>(nodes: &'a [BinderNode], id: &str) -> Option<&'a BinderNode> {
            for node in nodes {
                if node.id() == id {
                    return Some(node);
                }
                if let BinderNode::Folder(folder) = node {
                    if let Some(found) = walk(&folder.children, id) {
                        return Some(found);
                    }
                }
            }
            None
        }
        walk(&self.binder, id)
    }

    pub fn node_mut(&mut self, id: &str) -> Option<&mut BinderNode> {
        let path = sibling_vec_path(&self.binder, id)?;
        let siblings = children_at_path_mut(&mut self.binder, &path)?;
        let pos = siblings.iter().position(|n| n.id() == id)?;
        siblings.get_mut(pos)
    }

    /// `None` if the node does not exist; `Some(None)` if its parent is the root;
    /// `Some(Some(folder_id))` if it lives inside a folder.
    pub fn parent_folder_id(&self, id: &str) -> Option<Option<&str>> {
        fn walk<'a>(
            nodes: &'a [BinderNode],
            id: &str,
            parent: Option<&'a str>,
        ) -> Option<Option<&'a str>> {
            for node in nodes {
                if node.id() == id {
                    return Some(parent);
                }
                if let BinderNode::Folder(folder) = node {
                    if let Some(found) = walk(&folder.children, id, Some(&folder.id)) {
                        return Some(found);
                    }
                }
            }
            None
        }
        walk(&self.binder, id, None)
    }

    pub fn is_folder(&self, id: &str) -> bool {
        matches!(self.node(id), Some(BinderNode::Folder(_)))
    }

    fn next_numbered_title(&self, prefix: &str) -> String {
        let mut numbers = std::collections::HashSet::new();
        fn collect(nodes: &[BinderNode], prefix: &str, out: &mut std::collections::HashSet<usize>) {
            for node in nodes {
                if let Some(num) = node
                    .title()
                    .strip_prefix(prefix)
                    .and_then(|rest| rest.parse::<usize>().ok())
                {
                    out.insert(num);
                }
                if let BinderNode::Folder(folder) = node {
                    collect(&folder.children, prefix, out);
                }
            }
        }
        collect(&self.binder, prefix, &mut numbers);
        let mut n = 1;
        while numbers.contains(&n) {
            n += 1;
        }
        format!("{prefix}{n}")
    }

    fn insert_near(&mut self, anchor_id: Option<&str>, node: BinderNode) {
        if let Some(anchor) = anchor_id {
            if let Some(folder) = find_folder_mut(&mut self.binder, anchor) {
                folder.collapsed = false;
                folder.children.push(node);
                return;
            }
            if let Some(siblings) = find_siblings_mut(&mut self.binder, anchor) {
                if let Some(pos) = siblings.iter().position(|n| n.id() == anchor) {
                    siblings.insert(pos + 1, node);
                    return;
                }
            }
        }
        self.binder.push(node);
    }

    /// Create a new scene next to `anchor_id`: inside an anchor folder (expanding
    /// it), immediately after an anchor scene in its sibling list, or at root.
    /// Returns the new scene's id.
    pub fn create_scene_near(&mut self, anchor_id: Option<&str>) -> String {
        let title = self.next_numbered_title("Scene ");
        let scene = DocumentNode::new(title, "");
        let id = scene.id.clone();
        self.insert_near(anchor_id, BinderNode::Document(scene));
        self.touch();
        id
    }

    /// Create a new chapter/folder next to `anchor_id` with the same placement
    /// rule as [`Project::create_scene_near`]. Returns the new folder's id.
    pub fn create_folder_near(&mut self, anchor_id: Option<&str>) -> String {
        let title = self.next_numbered_title("Chapter ");
        let folder = FolderNode::new(title);
        let id = folder.id.clone();
        self.insert_near(anchor_id, BinderNode::Folder(folder));
        self.touch();
        id
    }

    pub fn set_node_title(&mut self, id: &str, title: impl Into<String>) -> bool {
        let title = title.into();
        let Some(node) = self.node_mut(id) else {
            return false;
        };
        if node.title() == title {
            return false;
        }
        *node.title_mut() = title;
        self.touch();
        true
    }

    pub fn set_collapsed(&mut self, id: &str, collapsed: bool) -> bool {
        let Some(BinderNode::Folder(folder)) = self.node_mut(id) else {
            return false;
        };
        if folder.collapsed == collapsed {
            return false;
        }
        folder.collapsed = collapsed;
        self.touch();
        true
    }

    pub fn toggle_collapsed(&mut self, id: &str) -> bool {
        let Some(BinderNode::Folder(folder)) = self.node_mut(id) else {
            return false;
        };
        folder.collapsed = !folder.collapsed;
        self.touch();
        true
    }

    /// Expand every folder on the path to `id` so `id` is visible in the binder.
    pub fn expand_ancestors(&mut self, id: &str) -> bool {
        let mut changed = false;
        expand_path(&mut self.binder, id, &mut changed);
        if changed {
            self.touch();
        }
        changed
    }

    pub fn move_up(&mut self, id: &str) -> bool {
        let Some(siblings) = find_siblings_mut(&mut self.binder, id) else {
            return false;
        };
        let Some(pos) = siblings.iter().position(|n| n.id() == id) else {
            return false;
        };
        if pos == 0 {
            return false;
        }
        siblings.swap(pos, pos - 1);
        self.touch();
        true
    }

    pub fn move_down(&mut self, id: &str) -> bool {
        let Some(siblings) = find_siblings_mut(&mut self.binder, id) else {
            return false;
        };
        let Some(pos) = siblings.iter().position(|n| n.id() == id) else {
            return false;
        };
        if pos + 1 >= siblings.len() {
            return false;
        }
        siblings.swap(pos, pos + 1);
        self.touch();
        true
    }

    /// Nest `id` at the end of its immediately preceding sibling folder.
    /// Fails if `id` is first among its siblings or the preceding sibling is a scene.
    pub fn indent_node(&mut self, id: &str) -> bool {
        let Some(siblings) = find_siblings_mut(&mut self.binder, id) else {
            return false;
        };
        let Some(pos) = siblings.iter().position(|n| n.id() == id) else {
            return false;
        };
        if pos == 0 || !matches!(siblings[pos - 1], BinderNode::Folder(_)) {
            return false;
        }
        let node = siblings.remove(pos);
        if let BinderNode::Folder(folder) = &mut siblings[pos - 1] {
            folder.collapsed = false;
            folder.children.push(node);
            self.touch();
            true
        } else {
            siblings.insert(pos, node);
            false
        }
    }

    /// Move `id` out of its parent folder to sit immediately after that folder in
    /// the grandparent's (or root's) sibling list. Fails when already at root.
    pub fn outdent_node(&mut self, id: &str) -> bool {
        let parent_id = match self.parent_folder_id(id) {
            Some(Some(parent_id)) => parent_id.to_string(),
            _ => return false,
        };
        let path = match sibling_vec_path(&self.binder, id) {
            Some(path) => path,
            None => return false,
        };
        let pos = {
            let Some(siblings) = children_at_path_mut(&mut self.binder, &path) else {
                return false;
            };
            let Some(pos) = siblings.iter().position(|n| n.id() == id) else {
                return false;
            };
            pos
        };
        let node = match children_at_path_mut(&mut self.binder, &path) {
            Some(siblings) => siblings.remove(pos),
            None => return false,
        };
        if let Some((target, index)) = sibling_slot_after(&mut self.binder, &parent_id) {
            target.insert(index, node);
            self.touch();
            true
        } else {
            if let Some(siblings) = children_at_path_mut(&mut self.binder, &path) {
                siblings.insert(pos.min(siblings.len()), node);
            }
            false
        }
    }

    /// Remove a node (and any folder subtree). If no scenes remain anywhere in
    /// the project, a fresh `"Scene 1"` is created at root so the manuscript is
    /// never scene-less. Returns the removed node.
    pub fn remove_node(&mut self, id: &str) -> Option<BinderNode> {
        let siblings = find_siblings_mut(&mut self.binder, id)?;
        let pos = siblings.iter().position(|n| n.id() == id)?;
        let removed = siblings.remove(pos);
        if self.scene_count() == 0 {
            self.binder
                .push(BinderNode::Document(DocumentNode::new("Scene 1", "")));
        }
        self.touch();
        Some(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_project() -> (Project, String, String, String, String, String) {
        let mut p = Project::new("Novel");
        let s1 = DocumentNode::new("Scene 1", "Alpha");
        let s2 = DocumentNode::new("Scene 2", "Beta");
        let s1_id = s1.id.clone();
        let s2_id = s2.id.clone();
        let ch1 = FolderNode {
            children: vec![BinderNode::Document(s1), BinderNode::Document(s2)],
            collapsed: true,
            ..FolderNode::new("Chapter 1")
        };
        let ch1_id = ch1.id.clone();
        let root_a = DocumentNode::new("Prologue", "Start");
        let root_a_id = root_a.id.clone();
        p.binder = vec![
            BinderNode::Folder(ch1),
            BinderNode::Document(root_a),
            BinderNode::Document(DocumentNode::new("Scene 4", "Delta")),
        ];
        let s4_id = p.binder[2].id().to_string();
        (p, ch1_id, s1_id, s2_id, root_a_id, s4_id)
    }

    #[test]
    fn folder_documents_and_parent_lookup() {
        let (p, ch1, s1, s2, root_a, _) = sample_project();
        let folder = match p.node(&ch1).unwrap() {
            BinderNode::Folder(f) => f,
            _ => panic!("expected folder"),
        };
        assert_eq!(folder.documents().len(), 2);
        assert_eq!(p.parent_folder_id(&s1), Some(Some(ch1.as_str())));
        assert_eq!(p.parent_folder_id(&root_a), Some(None));
        assert_eq!(p.parent_folder_id("missing"), None);
        assert!(p.is_folder(&ch1));
        assert!(!p.is_folder(&s1));
        assert_eq!(p.documents().count(), 4);
        assert_eq!(p.node(&s2).unwrap().title(), "Scene 2");
    }

    #[test]
    fn create_scene_near_folder_scene_and_root() {
        let (mut p, ch1, s1, _, root_a, _) = sample_project();
        p.validate().unwrap();

        let inside = p.create_scene_near(Some(&ch1));
        match p.node(&ch1).unwrap() {
            BinderNode::Folder(f) => {
                assert!(!f.collapsed, "selected folder must be expanded");
                assert_eq!(f.children.last().unwrap().id(), inside);
            }
            _ => panic!("folder"),
        }

        let after_s1 = p.create_scene_near(Some(&s1));
        assert_eq!(p.parent_folder_id(&after_s1), Some(Some(ch1.as_str())));
        match p.node(&ch1).unwrap() {
            BinderNode::Folder(f) => {
                let pos = f.children.iter().position(|n| n.id() == s1).unwrap();
                assert_eq!(f.children[pos + 1].id(), after_s1);
            }
            _ => unreachable!(),
        }

        let after_root = p.create_scene_near(Some(&root_a));
        assert_eq!(p.parent_folder_id(&after_root), Some(None));
        let root_ids: Vec<&str> = p.binder.iter().map(BinderNode::id).collect();
        let ra_pos = root_ids.iter().position(|id| *id == root_a).unwrap();
        assert_eq!(root_ids[ra_pos + 1], after_root);

        let default_id = p.create_scene_near(None);
        assert_eq!(p.binder.last().unwrap().id(), default_id);
        assert_eq!(p.parent_folder_id(&default_id), Some(None));

        p.validate().unwrap();
    }

    #[test]
    fn generated_titles_fill_gaps_without_collisions() {
        let (mut p, _, _s1, s2, _, _) = sample_project();
        // Remove "Scene 2" so slot 2 is free again.
        p.remove_node(&s2);
        let new_id = p.create_scene_near(None);
        assert_eq!(p.node(&new_id).unwrap().title(), "Scene 2");
        p.validate().unwrap();
    }

    #[test]
    fn rename_title_touches_only_on_change() {
        let (mut p, _, s1, _, _, _) = sample_project();
        p.modified = "2000-01-01T00:00:00+00:00".into();
        assert!(p.set_node_title(&s1, "Opening"));
        assert_eq!(p.node(&s1).unwrap().title(), "Opening");
        assert_ne!(p.modified, "2000-01-01T00:00:00+00:00");
        p.modified = "2000-01-01T00:00:00+00:00".into();
        assert!(!p.set_node_title(&s1, "Opening"));
        assert!(!p.set_node_title("missing", "Nope"));
        assert_eq!(p.modified, "2000-01-01T00:00:00+00:00");
    }

    #[test]
    fn move_up_down_respects_sibling_boundaries() {
        let (mut p, ch1, s1, s2, root_a, s4) = sample_project();
        assert!(!p.move_up(&s1));
        assert!(p.move_up(&s2));
        match p.node(&ch1).unwrap() {
            BinderNode::Folder(f) => assert_eq!(f.children[0].id(), s2),
            _ => unreachable!(),
        }
        assert!(p.move_down(&s2));
        assert!(!p.move_down(&s2));

        assert!(p.move_up(&s4));
        assert_eq!(p.binder[1].id(), s4);
        assert_eq!(p.binder[2].id(), root_a);
        assert_eq!(p.binder[0].id(), ch1);
        p.validate().unwrap();
    }

    #[test]
    fn indent_into_preceding_folder_and_outdent_after_it() {
        let (mut p, ch1, _, _, root_a, s4) = sample_project();
        // root_a's preceding sibling is a folder (Chapter 1).
        assert!(p.indent_node(&root_a));
        assert_eq!(p.parent_folder_id(&root_a), Some(Some(ch1.as_str())));
        match p.node(&ch1).unwrap() {
            BinderNode::Folder(f) => {
                assert!(!f.collapsed);
                assert_eq!(f.children.last().unwrap().id(), root_a);
            }
            _ => unreachable!(),
        }

        // Outdent root_a -> goes back right after Chapter 1 in root.
        assert!(p.outdent_node(&root_a));
        assert_eq!(p.parent_folder_id(&root_a), Some(None));
        assert_eq!(p.binder[1].id(), root_a);
        assert_eq!(p.binder[0].id(), ch1);

        // Indent s4 (root level, preceded by Document root_a) -> not allowed.
        assert!(!p.indent_node(&s4));
        // Outdent root-level node -> not allowed.
        assert!(!p.outdent_node(&root_a));

        // Multi-level nesting: indent inside ch1 then outdent once.
        let nested_folder_id = p.create_folder_near(Some(&ch1));
        assert_eq!(
            p.parent_folder_id(&nested_folder_id),
            Some(Some(ch1.as_str()))
        );
        assert!(p.outdent_node(&nested_folder_id));
        // Now sits at root right after Chapter 1 (before root_a).
        assert_eq!(p.binder[1].id(), nested_folder_id);
        assert_eq!(p.binder[2].id(), root_a);
        p.validate().unwrap();
    }

    #[test]
    fn remove_node_keeps_at_least_one_scene_and_subtrees_cleanly() {
        let (mut p, ch1, s1, _, _, _) = sample_project();
        let removed = p.remove_node(&s1).unwrap();
        assert_eq!(removed.id(), s1);
        assert_eq!(p.scene_count(), 3);

        // Removing a folder removes its whole subtree.
        let removed_folder = p.remove_node(&ch1).unwrap();
        assert!(matches!(removed_folder, BinderNode::Folder(_)));
        assert!(p.node(&s1).is_none());
        assert!(p.node(&ch1).is_none());
        assert_eq!(p.scene_count(), 2);
        p.validate().unwrap();

        // Removing all scenes triggers automatic "Scene 1" creation.
        let all_ids: Vec<String> = p
            .binder
            .iter()
            .filter(|n| matches!(n, BinderNode::Document(_)))
            .map(|n| n.id().to_string())
            .collect();
        for id in &all_ids {
            p.remove_node(id);
        }
        assert_eq!(p.scene_count(), 1);
        assert_eq!(p.binder.len(), 1);
        assert_eq!(p.binder[0].title(), "Scene 1");
        p.validate().unwrap();
    }

    #[test]
    fn expand_ancestors_expands_only_collapsed_ancestors() {
        let (mut p, ch1, s1, _, _, _) = sample_project();
        assert!(p.is_folder(&ch1));
        assert!(p.expand_ancestors(&s1));
        assert!(matches!(p.node(&ch1), Some(BinderNode::Folder(f)) if !f.collapsed));
        p.modified = "2000-01-01T00:00:00+00:00".into();
        assert!(!p.expand_ancestors(&s1));
        assert_eq!(p.modified, "2000-01-01T00:00:00+00:00");
    }
}
