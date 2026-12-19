use crate::types::{CfgBlockKind, CfgEdgeKind, Span};

type CfgBlock = (u32, CfgBlockKind, Span);
type CfgEdge = (u32, u32, CfgEdgeKind, Span);
type CfgFinish = (Vec<CfgBlock>, Vec<CfgEdge>);

#[derive(Clone, Copy, Debug)]
struct DraftBlock {
    id: u32,
    kind: CfgBlockKind,
    start: u32,
    end: u32,
}

#[derive(Clone, Copy, Debug)]
struct DraftEdge {
    from: u32,
    to: u32,
    kind: CfgEdgeKind,
    pos: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LoopTargets {
    pub break_target: u32,
    pub continue_target: u32,
}

/// Incremental CFG builder for one function/arrow. Block IDs are deterministic:
/// 0 = entry, 1 = exit, later blocks allocated in source order.
#[derive(Debug)]
pub struct CfgBuilder {
    blocks: Vec<DraftBlock>,
    edges: Vec<DraftEdge>,
    current: Option<u32>,
    loops: Vec<LoopTargets>,
    exceptions: Vec<u32>,
    next_id: u32,
    end_pos: u32,
}

impl CfgBuilder {
    #[must_use]
    pub fn new(_function_id: u32, start: u32) -> Self {
        Self {
            blocks: vec![
                DraftBlock {
                    id: 0,
                    kind: CfgBlockKind::Entry,
                    start,
                    end: start,
                },
                DraftBlock {
                    id: 1,
                    kind: CfgBlockKind::Exit,
                    start,
                    end: start,
                },
            ],
            edges: Vec::new(),
            current: Some(0),
            loops: Vec::new(),
            exceptions: Vec::new(),
            next_id: 2,
            end_pos: start,
        }
    }

    #[must_use]
    pub fn current(&self) -> Option<u32> {
        self.current
    }

    pub fn set_current(&mut self, block: Option<u32>) {
        self.current = block;
    }

    pub fn alloc(&mut self, kind: CfgBlockKind, pos: u32) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.blocks.push(DraftBlock {
            id,
            kind,
            start: pos,
            end: pos,
        });
        id
    }

    pub fn mark(&mut self, pos: u32) {
        self.end_pos = self.end_pos.max(pos);
        if let Some(id) = self.current
            && let Some(block) = self.blocks.get_mut(id as usize)
        {
            block.end = block.end.max(pos);
        }
    }

    pub fn edge_between(&mut self, from: u32, to: u32, kind: CfgEdgeKind, pos: u32) {
        self.mark_block(from, pos);
        self.mark_block(to, pos);
        self.edges.push(DraftEdge {
            from,
            to,
            kind,
            pos,
        });
    }

    pub fn edge_from_current(&mut self, to: u32, kind: CfgEdgeKind, pos: u32) {
        if let Some(from) = self.current {
            self.edge_between(from, to, kind, pos);
            self.mark_block(to, pos);
        }
    }

    pub fn finish_current(&mut self, kind: CfgEdgeKind, pos: u32) {
        if let Some(from) = self.current {
            self.edge_between(from, 1, kind, pos);
            self.current = None;
        }
        self.end_pos = self.end_pos.max(pos);
    }

    pub fn push_loop(&mut self, targets: LoopTargets) {
        self.loops.push(targets);
    }

    pub fn pop_loop(&mut self) {
        self.loops.pop();
    }

    #[must_use]
    pub fn loop_targets(&self) -> Option<LoopTargets> {
        self.loops.last().copied()
    }

    pub fn push_exception(&mut self, target: u32) {
        self.exceptions.push(target);
    }

    pub fn pop_exception(&mut self) {
        self.exceptions.pop();
    }

    #[must_use]
    pub fn exception_target(&self) -> Option<u32> {
        self.exceptions.last().copied()
    }

    fn mark_block(&mut self, id: u32, pos: u32) {
        if let Some(block) = self.blocks.get_mut(id as usize) {
            block.end = block.end.max(pos);
            block.start = block.start.min(pos);
        }
    }

    /// Finish the function: add a fallthrough edge to exit when the current
    /// block is reachable, normalize exit/entry spans, and return facts.
    #[must_use]
    pub fn finish(mut self, end_pos: u32) -> CfgFinish {
        self.end_pos = self.end_pos.max(end_pos);
        if let Some(current) = self.current
            && current != 1
        {
            self.edge_between(current, 1, CfgEdgeKind::Fallthrough, end_pos);
        }
        for block in &mut self.blocks {
            block.end = block.end.max(block.start);
            if block.id == 1 {
                block.end = block.end.max(end_pos);
            }
        }
        let blocks = self
            .blocks
            .iter()
            .map(|block| {
                (
                    block.id,
                    block.kind,
                    Span::new(block.start.min(block.end), block.end),
                )
            })
            .collect();
        let edges = self
            .edges
            .iter()
            .map(|edge| (edge.from, edge.to, edge.kind, Span::new(edge.pos, edge.pos)))
            .collect();
        (blocks, edges)
    }
}
