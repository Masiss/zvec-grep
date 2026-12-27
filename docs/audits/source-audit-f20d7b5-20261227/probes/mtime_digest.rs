fn canonical_mtime(value: Option<u64>) -> String {
    value.unwrap_or_default().to_string()
}

fn main() {
    let unknown = canonical_mtime(None);
    let epoch_zero = canonical_mtime(Some(0));
    println!("None={unknown:?} Some(0)={epoch_zero:?} equal={}", unknown == epoch_zero);
}
