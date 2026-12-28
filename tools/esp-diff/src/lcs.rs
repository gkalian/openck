//! An edit script by the longest common subsequence.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Same(usize, usize),
    Del(usize),
    Ins(usize),
}

/// No table larger than this is built: the middle is treated as replaced entirely.
const MAX_CELLS: usize = 16 << 20;

pub fn script<T: PartialEq>(a: &[T], b: &[T]) -> Vec<Op> {
    let pre = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let suf = a[pre..]
        .iter()
        .rev()
        .zip(b[pre..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (ma, mb) = (&a[pre..a.len() - suf], &b[pre..b.len() - suf]);
    let mut out: Vec<Op> = (0..pre).map(|i| Op::Same(i, i)).collect();
    let (n, m) = (ma.len(), mb.len());
    if n * m <= MAX_CELLS {
        // t[i][j] is the LCS length of suffixes ma[i..], mb[j..].
        let w = m + 1;
        let mut t = vec![0u32; (n + 1) * w];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                t[i * w + j] = if ma[i] == mb[j] {
                    t[(i + 1) * w + j + 1] + 1
                } else {
                    t[(i + 1) * w + j].max(t[i * w + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n || j < m {
            if i < n && j < m && ma[i] == mb[j] {
                out.push(Op::Same(pre + i, pre + j));
                i += 1;
                j += 1;
            } else if j < m && (i == n || t[i * w + j + 1] >= t[(i + 1) * w + j]) {
                out.push(Op::Ins(pre + j));
                j += 1;
            } else {
                out.push(Op::Del(pre + i));
                i += 1;
            }
        }
    } else {
        out.extend((0..n).map(|i| Op::Del(pre + i)));
        out.extend((0..m).map(|j| Op::Ins(pre + j)));
    }
    out.extend((0..suf).map(|k| Op::Same(a.len() - suf + k, b.len() - suf + k)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(a: &[char], b: &[char], s: &[Op]) -> (String, String) {
        let mut x = String::new();
        let mut y = String::new();
        for op in s {
            match *op {
                Op::Same(i, j) => {
                    assert_eq!(a[i], b[j]);
                    x.push(a[i]);
                    y.push(b[j]);
                }
                Op::Del(i) => x.push(a[i]),
                Op::Ins(j) => y.push(b[j]),
            }
        }
        (x, y)
    }

    #[test]
    fn covers_both_sides() {
        let a: Vec<char> = "abcxdef".chars().collect();
        let b: Vec<char> = "abyczdf".chars().collect();
        let s = script(&a, &b);
        let (x, y) = apply(&a, &b, &s);
        assert_eq!(x, "abcxdef");
        assert_eq!(y, "abyczdf");
        let same = s.iter().filter(|o| matches!(o, Op::Same(..))).count();
        assert_eq!(same, 5); // a b c d f
    }
}
