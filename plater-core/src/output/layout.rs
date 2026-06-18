pub(super) fn integer_ceil_sqrt(value: usize) -> usize {
    let mut cols = 1usize;
    while cols * cols < value {
        cols += 1;
    }
    cols
}
