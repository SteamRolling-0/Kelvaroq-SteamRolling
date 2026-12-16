include!(concat!(env!("OUT_DIR"), "/task_graph.rs"));

pub fn for_image(digest: &str) -> Option<&'static TaskGraph> {
    crate::by_digest(&GRAPHS, digest, |graph| graph.blake3)
}
