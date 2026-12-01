//! Loop regions used by partial wave execution analysis.

/// Each reachable back edge identifies a loop body, keyed by its header.
/// Limit the reverse walk to blocks also reachable from that header. This
/// excludes the entry of a loop with more than one incoming edge.
pub(super) fn loop_bodies(successors: &[Vec<usize>]) -> Vec<Option<Vec<bool>>> {
    let count = successors.len();
    if count == 0 {
        return Vec::new();
    }
    let mut predecessors = vec![Vec::new(); count];
    for (from, edges) in successors.iter().enumerate() {
        for &to in edges {
            predecessors[to].push(from);
        }
    }
    let mut visited = vec![false; count];
    let mut postorder = Vec::with_capacity(count);
    let mut frames = vec![(0, 0)];
    visited[0] = true;
    while let Some((block, edge)) = frames.last_mut() {
        if let Some(&next) = successors[*block].get(*edge) {
            *edge += 1;
            if !std::mem::replace(&mut visited[next], true) {
                frames.push((next, 0));
            }
        } else {
            postorder.push(*block);
            frames.pop();
        }
    }
    let mut order = vec![usize::MAX; count];
    for (index, block) in postorder.into_iter().rev().enumerate() {
        order[block] = index;
    }

    let mut reach = vec![None; count];
    let mut bodies = vec![None; count];
    for latch in (0..count).filter(|&block| visited[block]) {
        for &header in successors[latch].iter().filter(|&&block| order[block] <= order[latch]) {
            let reachable = reach[header].get_or_insert_with(|| {
                let mut reachable = vec![false; count];
                let mut pending = vec![header];
                while let Some(block) = pending.pop() {
                    if !std::mem::replace(&mut reachable[block], true) {
                        pending.extend(successors[block].iter().copied());
                    }
                }
                reachable
            });
            if !reachable[latch] {
                continue;
            }
            let body = bodies[header].get_or_insert_with(|| vec![false; count]);
            body[header] = true;
            let mut pending = vec![latch];
            while let Some(block) = pending.pop() {
                if !std::mem::replace(&mut body[block], true) {
                    pending.extend(predecessors[block].iter().copied().filter(|&block| visited[block] && reachable[block]));
                }
            }
        }
    }
    bodies
}
