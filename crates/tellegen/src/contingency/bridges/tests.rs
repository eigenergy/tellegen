use super::*;

// For each of 256 graphs, physically remove every column in turn and
// compare reachability from all four roots. Include a reversed parallel
// circuit and a self loop.
#[test]
fn cuts_match_exhaustive_edge_removal() {
    let from = [0, 0, 0, 1, 1, 2, 1, 2];
    let to = [1, 2, 3, 2, 3, 3, 0, 2];
    for mask in 0..256 {
        let closed: [bool; 8] = std::array::from_fn(|e| mask & (1 << e) != 0);
        let before = components(4, &from, &to, &closed);
        for root in 0..4 {
            let tree = bridge_tree(4, &from, &to, &closed, root);
            for (e, &i) in from.iter().enumerate() {
                let mut post = closed;
                post[e] = false;
                let after = components(4, &from, &to, &post);
                let bridge = closed[e] && after[i] != after[to[e]];
                assert_eq!(tree.bridge[e], bridge);
                // Other components have their own traversal root.
                if before[i] != before[root] {
                    continue;
                }
                let mut cut = 0;
                for k in 0..4 {
                    let lost = before[k] == before[root] && after[k] != after[root];
                    assert_eq!(tree.separates(e, k), Some(lost));
                    cut += u32::from(lost);
                }
                assert_eq!(tree.cut_size(e), Some(cut));
            }
            assert_eq!(tree.separates(0, 4), None);
            assert_eq!(tree.cut_size(8), None);
        }
    }
}

#[test]
fn a_deep_radial_feeder_needs_no_recursion() {
    let n = 100_000;
    let from: Vec<_> = (1..n).collect();
    let to: Vec<_> = (0..n - 1).collect();
    let tree = bridge_tree(n, &from, &to, &vec![true; n - 1], n - 1);
    for e in 0..n - 1 {
        assert_eq!(tree.cut_size(e), Some(e as u32 + 1));
        assert_eq!(tree.separates(e, 0), Some(true));
        assert_eq!(tree.separates(e, n - 1), Some(false));
    }
}
