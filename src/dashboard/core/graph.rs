use super::DashboardError;
use crate::config::Config;
use crate::shared::domain::entity_names::EXTRACTOR_KINDS;
use crate::shared::domain::model::Document;
use crate::shared::infrastructure::index_paths::IndexPaths;
use crate::shared::infrastructure::store::query::{
    GraphEdge, GraphEntity, GraphNode, GraphSnapshot,
};
use crate::shared::infrastructure::store::IndexReader;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[derive(Debug, Clone, serde::Serialize)]
pub struct Node {
    pub id: String,
    pub title: String,
    pub source_type: String,
    pub chunks: u32,
    pub inbound: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_kind: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_id: Option<String>,
}

impl From<GraphNode> for Node {
    fn from(n: GraphNode) -> Node {
        Node {
            id: n.id,
            title: n.title,
            source_type: n.source_type,
            chunks: n.chunks,
            inbound: n.inbound,
            agent: n.agent,
            memory_kind: None,
            memory_id: None,
        }
    }
}

pub const DEFAULT_MIN_DOCS: u32 = 2;
pub const MAX_GRAPH_ENTITIES: usize = 400;

#[derive(Debug, Clone, serde::Serialize)]
pub struct EntityNode {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub docs: u32,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub entities: Vec<EntityNode>,
    pub entities_total: u32,
    pub entities_shown: u32,
    pub tags: Vec<String>,
    pub edges: Vec<GraphEdge>,
}

pub fn graph(cfg: &Config, min_docs: u32) -> Result<Graph, DashboardError> {
    let db = Config::db_path();
    let mut graph = if IndexPaths::of(&db).has_no_index_yet() {
        Graph {
            nodes: Vec::new(),
            entities: Vec::new(),
            entities_total: 0,
            entities_shown: 0,
            tags: Vec::new(),
            edges: Vec::new(),
        }
    } else {
        let snap = {
            let store = IndexReader::open(&db, cfg.embed.dimensions)?;
            store.graph_snapshot()?
        };
        from_snapshot_for(cfg, snap, min_docs)
    };
    if cfg.memory.enabled {
        fold_in_memories(&mut graph);
    }
    Ok(graph)
}

pub fn from_snapshot_for(cfg: &Config, mut snap: GraphSnapshot, min_docs: u32) -> Graph {
    if !cfg.entities.enabled {
        snap.entities
            .retain(|e| !EXTRACTOR_KINDS.contains(&e.kind.as_str()));
    }
    from_snapshot(snap, min_docs)
}

pub fn from_snapshot(snap: GraphSnapshot, min_docs: u32) -> Graph {
    let mut docs_of: HashMap<&str, BTreeSet<&str>> = HashMap::new();
    for edge in snap.edges.iter().filter(|e| e.kind == "mentions") {
        docs_of.entry(&edge.to).or_default().insert(&edge.from);
    }
    let mut groups: BTreeMap<String, Vec<&GraphEntity>> = BTreeMap::new();
    let mut exempt: Vec<EntityNode> = Vec::new();
    let mut entities: Vec<EntityNode> = Vec::new();
    let mut group_of: HashMap<&str, String> = HashMap::new();
    for entity in &snap.entities {
        if EXTRACTOR_KINDS.contains(&entity.kind.as_str()) {
            let id = format!(
                "entity:{}",
                crate::shared::domain::entity_names::normalize(&entity.name)
            );
            group_of.insert(&entity.id, id.clone());
            groups.entry(id).or_default().push(entity);
        } else {
            exempt.push(EntityNode {
                id: entity.id.clone(),
                name: entity.name.clone(),
                kind: entity.kind.clone(),
                docs: docs_of
                    .get(entity.id.as_str())
                    .map_or(0, |d| d.len() as u32),
            });
        }
    }
    for (id, members) in groups {
        let mut docs: BTreeSet<&str> = BTreeSet::new();
        let mut by_kind: BTreeMap<&str, usize> = BTreeMap::new();
        let mut by_name: BTreeMap<&str, usize> = BTreeMap::new();
        for member in &members {
            let member_docs = docs_of.get(member.id.as_str());
            let count = member_docs.map_or(0, BTreeSet::len);
            docs.extend(member_docs.into_iter().flatten().copied());
            *by_kind.entry(&member.kind).or_default() += count;
            *by_name.entry(&member.name).or_default() += count;
        }
        if (docs.len() as u32) < min_docs {
            continue;
        }
        entities.push(EntityNode {
            id,
            name: most_frequent(&by_name),
            kind: most_frequent(&by_kind),
            docs: docs.len() as u32,
        });
    }
    let entities_total = entities.len() as u32;
    entities.sort_by(|a, b| b.docs.cmp(&a.docs).then_with(|| a.id.cmp(&b.id)));
    entities.truncate(MAX_GRAPH_ENTITIES);
    let entities_shown = entities.len() as u32;
    entities.extend(exempt);
    let kept: HashSet<String> = entities.iter().map(|e| e.id.clone()).collect();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let edges = snap
        .edges
        .into_iter()
        .filter_map(|mut e| {
            if e.kind == "mentions" {
                if let Some(group) = group_of.get(e.to.as_str()) {
                    e.to = group.clone();
                }
                if !kept.contains(&e.to) || !seen.insert((e.from.clone(), e.to.clone())) {
                    return None;
                }
            }
            Some(e)
        })
        .collect();
    Graph {
        nodes: snap.nodes.into_iter().map(Node::from).collect(),
        entities,
        entities_total,
        entities_shown,
        tags: snap.tags,
        edges,
    }
}

fn most_frequent(counts: &BTreeMap<&str, usize>) -> String {
    counts
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(k, _)| (*k).to_string())
        .unwrap_or_default()
}

fn fold_in_memories(graph: &mut Graph) {
    let reader = crate::contexts::memory::MemoryReader::at_default_root();
    let Ok(mems) = crate::contexts::memory::ListMemoriesHandler::new(&reader)
        .handle(&crate::contexts::memory::Filter::default())
    else {
        return;
    };
    let mut projects: std::collections::BTreeSet<String> = Default::default();
    for m in &mems {
        graph.nodes.push(Node {
            id: m.doc_id.clone(),
            title: m.title.clone(),
            source_type: "memory".to_string(),
            chunks: 1,
            inbound: 0,
            agent: None,
            memory_kind: Some(m.facts.kind.as_str()),
            memory_id: Some(m.id.clone()),
        });
        if let Some(s) = &m.facts.session {
            graph.edges.push(GraphEdge {
                from: m.doc_id.clone(),
                to: Document::new_id(s),
                kind: "distilled-from".to_string(),
            });
        }
        if let Some(p) = &m.facts.project {
            projects.insert(p.clone());
            graph.edges.push(GraphEdge {
                from: m.doc_id.clone(),
                to: format!("project:{p}"),
                kind: "scoped-to".to_string(),
            });
        }
    }
    for p in projects {
        graph.nodes.push(Node {
            id: format!("project:{p}"),
            title: p,
            source_type: "project".to_string(),
            chunks: 0,
            inbound: 0,
            agent: None,
            memory_kind: None,
            memory_id: None,
        });
    }
}
