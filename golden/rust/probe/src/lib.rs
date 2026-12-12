pub fn add(a: i32, b: i32) -> i32 {
    a + b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg_attr(any(), crucible(group = "db"))]
    #[test]
    fn adds() {
        assert_eq!(add(1, 2), 3);
    }

    #[test]
    fn fails() {
        assert_eq!(add(1, 1), 3);
    }

    #[test]
    #[ignore]
    fn later() {}
}
