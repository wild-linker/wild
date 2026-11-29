use rayon::iter::IntoParallelRefIterator;
use rayon::iter::ParallelIterator;
use std::hash::BuildHasher as _;
use std::hash::Hasher as _;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering;

/// Maximum number of parallel refinement rounds before falling back to Valmari (2012).
const MAX_PARALLEL_REFINEMENT_ROUNDS: usize = 8;

/// Refines an initial equivalence partition over a labeled directed graph to its coarsest
/// fixpoint. Each class in `active_classes` must contain at least two vertices sharing the same
/// out-degree (>= 1), and `class_id` must assign distinct IDs to distinct initial classes.
pub(crate) fn refine_partitions(
    class_id: &mut [u32],
    mut active_classes: Vec<Vec<u32>>,
    edges: &[u32],
    edge_indices: &[u32],
    next_class_id: &mut u32,
) {
    refine_partitions_with_limit(
        class_id,
        &mut active_classes,
        edges,
        edge_indices,
        next_class_id,
        MAX_PARALLEL_REFINEMENT_ROUNDS,
    );
}

fn refine_partitions_with_limit(
    class_id: &mut [u32],
    active_classes: &mut Vec<Vec<u32>>,
    edges: &[u32],
    edge_indices: &[u32],
    next_class_id: &mut u32,
    max_parallel_rounds: usize,
) {
    for _ in 0..max_parallel_rounds {
        if active_classes.is_empty() {
            return;
        }
        let changed = refine_parallel_round(
            class_id,
            active_classes,
            edges,
            edge_indices,
            next_class_id,
        );
        if !changed {
            return;
        }
    }

    if !active_classes.is_empty() {
        refine_valmari(class_id, active_classes, edges, edge_indices, next_class_id);
    }
}

#[inline(always)]
fn vertex_edges<'a>(v: u32, edges: &'a [u32], edge_indices: &[u32]) -> &'a [u32] {
    let start = edge_indices[v as usize] as usize;
    let end = edge_indices[v as usize + 1] as usize;
    &edges[start..end]
}

#[inline(always)]
fn same_edge_classes(a: u32, b: u32, class_id: &[u32], edges: &[u32], edge_indices: &[u32]) -> bool {
    let ea = vertex_edges(a, edges, edge_indices);
    let eb = vertex_edges(b, edges, edge_indices);
    debug_assert_eq!(ea.len(), eb.len());
    ea.iter()
        .zip(eb.iter())
        .all(|(&ta, &tb)| class_id[ta as usize] == class_id[tb as usize])
}

fn hash_edge_classes(v: u32, class_id: &[u32], edges: &[u32], edge_indices: &[u32]) -> u64 {
    let mut hasher = foldhash::fast::FixedState::default().build_hasher();
    for &target in vertex_edges(v, edges, edge_indices) {
        hasher.write_u32(class_id[target as usize]);
    }
    hasher.finish()
}

struct SplitResult {
    kept_classes: Vec<Vec<u32>>,
    updates: Vec<(u32, u32)>,
}

fn refine_parallel_round(
    class_id: &mut [u32],
    active_classes: &mut Vec<Vec<u32>>,
    edges: &[u32],
    edge_indices: &[u32],
    next_class_id: &mut u32,
) -> bool {
    let next_id = AtomicU32::new(*next_class_id);

    let results: Vec<SplitResult> = active_classes
        .par_iter()
        .map(|members| {
            if members.len() == 2 {
                let a = members[0];
                let b = members[1];
                if same_edge_classes(a, b, class_id, edges, edge_indices) {
                    return SplitResult {
                        kept_classes: vec![members.clone()],
                        updates: Vec::new(),
                    };
                }
                let new_id = next_id.fetch_add(1, Ordering::Relaxed);
                return SplitResult {
                    kept_classes: Vec::new(),
                    updates: vec![(b, new_id)],
                };
            }

            let first = members[0];
            if members[1..]
                .iter()
                .all(|&u| same_edge_classes(first, u, class_id, edges, edge_indices))
            {
                return SplitResult {
                    kept_classes: vec![members.clone()],
                    updates: Vec::new(),
                };
            }

            let mut hashed: Vec<(u64, u32)> = members
                .iter()
                .map(|&v| (hash_edge_classes(v, class_id, edges, edge_indices), v))
                .collect();
            hashed.sort_unstable_by_key(|&(h, _)| h);

            let mut sub_classes: Vec<Vec<u32>> = Vec::new();
            let mut i = 0;
            while i < hashed.len() {
                let h = hashed[i].0;
                let run_start = i;
                while i < hashed.len() && hashed[i].0 == h {
                    i += 1;
                }
                let base_len = sub_classes.len();
                for &(_, v) in &hashed[run_start..i] {
                    if let Some(group) = sub_classes[base_len..]
                        .iter_mut()
                        .find(|g| same_edge_classes(g[0], v, class_id, edges, edge_indices))
                    {
                        group.push(v);
                    } else {
                        sub_classes.push(vec![v]);
                    }
                }
            }

            // Keep the largest sub-class on the existing class ID to minimize writes.
            let largest_idx = sub_classes
                .iter()
                .enumerate()
                .max_by_key(|(_, g)| g.len())
                .map_or(0, |(idx, _)| idx);

            let mut kept_classes = Vec::new();
            let mut updates = Vec::new();
            for (idx, group) in sub_classes.into_iter().enumerate() {
                if idx != largest_idx {
                    let new_id = next_id.fetch_add(1, Ordering::Relaxed);
                    for &v in &group {
                        updates.push((v, new_id));
                    }
                }
                if group.len() >= 2 {
                    kept_classes.push(group);
                }
            }

            SplitResult {
                kept_classes,
                updates,
            }
        })
        .collect();

    let new_next_id = next_id.into_inner();
    let changed = new_next_id != *next_class_id;
    *next_class_id = new_next_id;

    if !changed {
        return false;
    }

    active_classes.clear();
    for result in results {
        for (v, cid) in result.updates {
            class_id[v as usize] = cid;
        }
        active_classes.extend(result.kept_classes);
    }

    true
}

/// Array-based refinable partition from Valmari (2012), "Fast brief practical DFA minimization".
struct RefinablePartition {
    num_sets: usize,
    elems: Vec<u32>,
    loc: Vec<u32>,
    sidx: Vec<u32>,
    first: Vec<u32>,
    past: Vec<u32>,
    marked: Vec<u32>,
    touched: Vec<u32>,
}

impl RefinablePartition {
    fn from_groups(num_elems: usize, groups: &[Vec<u32>]) -> Self {
        let mut elems = Vec::with_capacity(num_elems);
        let mut loc = vec![0u32; num_elems];
        let mut sidx = vec![0u32; num_elems];
        let mut first = Vec::with_capacity(groups.len());
        let mut past = Vec::with_capacity(groups.len());

        for (set_id, group) in groups.iter().enumerate() {
            first.push(elems.len() as u32);
            for &e in group {
                loc[e as usize] = elems.len() as u32;
                sidx[e as usize] = set_id as u32;
                elems.push(e);
            }
            past.push(elems.len() as u32);
        }

        let num_sets = groups.len();
        Self {
            num_sets,
            elems,
            loc,
            sidx,
            first,
            past,
            marked: vec![0; num_sets],
            touched: Vec::new(),
        }
    }

    #[inline(always)]
    fn mark(&mut self, e: u32) {
        let s = self.sidx[e as usize] as usize;
        let l = self.loc[e as usize] as usize;
        let f = (self.first[s] + self.marked[s]) as usize;
        if l < f {
            return;
        }
        if l != f {
            let other = self.elems[f];
            self.elems[f] = e;
            self.elems[l] = other;
            self.loc[e as usize] = f as u32;
            self.loc[other as usize] = l as u32;
        }
        if self.marked[s] == 0 {
            self.touched.push(s as u32);
        }
        self.marked[s] += 1;
    }

    fn split(&mut self) {
        let touched_len = self.touched.len();
        for idx in 0..touched_len {
            let s = self.touched[idx] as usize;
            let m = self.marked[s];
            self.marked[s] = 0;

            let f = self.first[s];
            let p = self.past[s];
            let size = p - f;
            if m == 0 || m == size {
                continue;
            }

            let split_point = f + m;
            let new_set = self.num_sets as u32;
            self.num_sets += 1;

            // Keep the larger half in `s` and assign the smaller half to `new_set` so every
            // element moves into a new set at most log2(n) times.
            let (new_first, new_past) = if m <= size - m {
                self.first[s] = split_point;
                (f, split_point)
            } else {
                self.past[s] = split_point;
                (split_point, p)
            };

            self.first.push(new_first);
            self.past.push(new_past);
            self.marked.push(0);

            for pos in new_first..new_past {
                let e = self.elems[pos as usize];
                self.sidx[e as usize] = new_set;
            }
        }
        self.touched.clear();
    }
}

/// Refines the remaining active classes to their exact fixpoint in O(n + m log m) time using
/// Valmari's dual refinable partition algorithm.
fn refine_valmari(
    class_id: &mut [u32],
    active_classes: &[Vec<u32>],
    edges: &[u32],
    edge_indices: &[u32],
    next_class_id: &mut u32,
) {
    let mut global_to_local = vec![u32::MAX; class_id.len()];
    let mut local_to_global = Vec::new();
    let mut local_groups = Vec::with_capacity(active_classes.len());

    for members in active_classes {
        let mut group = Vec::with_capacity(members.len());
        for &v in members {
            let local_id = local_to_global.len() as u32;
            global_to_local[v as usize] = local_id;
            local_to_global.push(v);
            group.push(local_id);
        }
        local_groups.push(group);
    }

    let n = local_to_global.len();
    if n == 0 {
        return;
    }

    let mut blocks = RefinablePartition::from_groups(n, &local_groups);

    // Collect transitions out of active vertices. Edges targeting finalized (non-active) vertices
    // still participate in initial cord partitioning so vertices split in the last parallel round
    // still propagate into `blocks`, while only active targets need incoming edges for later
    // block splits.
    let mut tail: Vec<u32> = Vec::new();
    let mut head: Vec<u32> = Vec::new();
    let mut cord_keys: Vec<(u32, bool, u32, u32)> = Vec::new();

    for local_u in 0..n {
        let u = local_to_global[local_u];
        for (edge_pos, &v) in vertex_edges(u, edges, edge_indices).iter().enumerate() {
            let local_v = global_to_local[v as usize];
            let t = tail.len() as u32;
            tail.push(local_u as u32);
            head.push(local_v);
            if local_v == u32::MAX {
                cord_keys.push((edge_pos as u32, false, class_id[v as usize], t));
            } else {
                cord_keys.push((edge_pos as u32, true, blocks.sidx[local_v as usize], t));
            }
        }
    }

    let m = tail.len();
    if m == 0 {
        return;
    }

    // Build incoming transition CSR indexed by active head state.
    let mut in_first = vec![0u32; n + 1];
    let mut active_edge_count = 0usize;
    for &h in &head {
        if h != u32::MAX {
            in_first[h as usize + 1] += 1;
            active_edge_count += 1;
        }
    }
    for i in 1..=n {
        in_first[i] += in_first[i - 1];
    }
    let mut in_trans = vec![0u32; active_edge_count];
    let mut in_cursor = in_first[..n].to_vec();
    for (t, &h) in head.iter().enumerate() {
        if h != u32::MAX {
            let pos = in_cursor[h as usize] as usize;
            in_trans[pos] = t as u32;
            in_cursor[h as usize] += 1;
        }
    }

    // Partition transitions into initial cords by (edge_pos, target class).
    cord_keys.sort_unstable_by_key(|&(label, is_active, target_cls, _)| {
        (label, is_active, target_cls)
    });
    let mut cord_groups: Vec<Vec<u32>> = Vec::new();
    let mut i = 0;
    while i < cord_keys.len() {
        let key = (cord_keys[i].0, cord_keys[i].1, cord_keys[i].2);
        let mut group = Vec::new();
        while i < cord_keys.len() && (cord_keys[i].0, cord_keys[i].1, cord_keys[i].2) == key {
            group.push(cord_keys[i].3);
            i += 1;
        }
        cord_groups.push(group);
    }

    let mut cords = RefinablePartition::from_groups(m, &cord_groups);
    let mut b_cursor = blocks.num_sets;
    let mut c_cursor = 0;

    while c_cursor < cords.num_sets {
        let c = c_cursor;
        c_cursor += 1;
        for pos in cords.first[c]..cords.past[c] {
            let t = cords.elems[pos as usize] as usize;
            blocks.mark(tail[t]);
        }
        blocks.split();

        while b_cursor < blocks.num_sets {
            let b = b_cursor;
            b_cursor += 1;
            for pos in blocks.first[b]..blocks.past[b] {
                let q = blocks.elems[pos as usize] as usize;
                for k in in_first[q]..in_first[q + 1] {
                    cords.mark(in_trans[k as usize]);
                }
            }
            cords.split();
        }
    }

    // Write refined block IDs back into `class_id`. Initial block indices keep their existing ID,
    // while newly created blocks receive fresh IDs.
    let initial_num_blocks = active_classes.len();
    for b in initial_num_blocks..blocks.num_sets {
        let new_id = *next_class_id;
        *next_class_id += 1;
        for pos in blocks.first[b]..blocks.past[b] {
            let local_q = blocks.elems[pos as usize] as usize;
            class_id[local_to_global[local_q] as usize] = new_id;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canonical_partition(class_id: &[u32]) -> Vec<Vec<u32>> {
        let mut by_class: hashbrown::HashMap<u32, Vec<u32>> = hashbrown::HashMap::new();
        for (v, &cid) in class_id.iter().enumerate() {
            by_class.entry(cid).or_default().push(v as u32);
        }
        let mut groups: Vec<Vec<u32>> = by_class
            .into_values()
            .map(|mut g| {
                g.sort_unstable();
                g
            })
            .collect();
        groups.sort();
        groups
    }

    #[test]
    fn valmari_fallback_handles_deep_chain() {
        // Two chains of length 1000 that differ only at the last vertex.
        let len = 1000usize;
        let n = len * 2;
        let mut class_id = vec![0u32; n];
        class_id[len - 1] = 1;
        class_id[n - 1] = 2;

        let mut edges = Vec::new();
        let mut edge_indices = Vec::with_capacity(n + 1);
        edge_indices.push(0);
        for i in 0..n {
            if i != len - 1 && i != n - 1 {
                edges.push((i + 1) as u32);
            }
            edge_indices.push(edges.len() as u32);
        }

        let mut active = vec![
            (0..len - 1)
                .chain(len..n - 1)
                .map(|i| i as u32)
                .collect::<Vec<_>>(),
        ];
        let mut next_id = 3;
        refine_partitions_with_limit(&mut class_id, &mut active, &edges, &edge_indices, &mut next_id, 4);

        // Every vertex in the two chains must end up in its own singleton class.
        let groups = canonical_partition(&class_id);
        assert_eq!(groups.len(), n);
    }

    #[test]
    fn parallel_and_valmari_agree_on_generated_graphs() {
        // Simple xorshift64 PRNG so the test is deterministic without extra dependencies.
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next_u64 = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };

        for case in 0..64 {
            let n = 12 + (case % 40);
            let num_initial_classes = 2 + (case % 4);
            let out_deg = 1 + (case % 3);

            let mut init_class = vec![0u32; n];
            let mut groups_by_cls = vec![Vec::new(); num_initial_classes];
            for (v, cid) in init_class.iter_mut().enumerate() {
                let c = (next_u64() as usize) % num_initial_classes;
                *cid = c as u32;
                groups_by_cls[c].push(v as u32);
            }

            let mut edges = Vec::with_capacity(n * out_deg);
            let mut edge_indices = Vec::with_capacity(n + 1);
            edge_indices.push(0);
            for _ in 0..n {
                for _ in 0..out_deg {
                    edges.push(((next_u64() as usize) % n) as u32);
                }
                edge_indices.push(edges.len() as u32);
            }

            let active_init: Vec<Vec<u32>> = groups_by_cls
                .into_iter()
                .filter(|g| g.len() >= 2)
                .collect();

            // Pure parallel refinement (high round limit).
            let mut class_par = init_class.clone();
            let mut active_par = active_init.clone();
            let mut next_par = num_initial_classes as u32;
            refine_partitions_with_limit(
                &mut class_par,
                &mut active_par,
                &edges,
                &edge_indices,
                &mut next_par,
                n + 1,
            );

            // Hybrid hitting Valmari immediately after 1 parallel round.
            let mut class_val = init_class.clone();
            let mut active_val = active_init.clone();
            let mut next_val = num_initial_classes as u32;
            refine_partitions_with_limit(
                &mut class_val,
                &mut active_val,
                &edges,
                &edge_indices,
                &mut next_val,
                1,
            );

            assert_eq!(
                canonical_partition(&class_par),
                canonical_partition(&class_val),
                "Mismatch on generated graph case {case}"
            );
        }
    }
}
