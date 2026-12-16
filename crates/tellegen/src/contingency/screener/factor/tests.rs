use super::{factorize, trusted};

#[test]
fn a_large_tie_weight_cannot_hide_a_wrong_pivot_elsewhere() {
    // A grounded path with one stiff tie. A local row error would be
    // tiny relative to the largest diagonal in the whole system.
    let n = 2048;
    let mut entries: Vec<_> = (0..n).map(|i| (i, i, 0.25)).collect();
    for i in 1..n {
        let w = if i == n / 4 { 2.5e7 } else { 5. };
        entries.extend([(i, i, w), (i - 1, i - 1, w), (i, i - 1, -w), (i - 1, i, -w)]);
    }
    let (factor, _) = factorize(n, &entries).unwrap();
    assert!(trusted(&factor, n, &entries));

    // Build a valid factor of the wrong matrix. The perturbation is
    // below 1e-9 of the largest diagonal yet changes the low-weight row.
    let mut changed = entries.clone();
    changed.push((3 * n / 4, 3 * n / 4, 0.01));
    let (wrong, _) = factorize(n, &changed).unwrap();
    assert!(!trusted(&wrong, n, &entries));
}
