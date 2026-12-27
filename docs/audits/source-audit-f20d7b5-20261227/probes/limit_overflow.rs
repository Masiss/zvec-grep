use std::env;

fn recall_target(limit: usize) -> usize {
    (limit * 5).max(50)
}

fn main() {
    let limit = env::args()
        .nth(1)
        .expect("limit argument")
        .parse::<usize>()
        .expect("usize limit");
    println!("limit={limit} target={}", recall_target(limit));
}
