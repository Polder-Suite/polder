fn main() {
    // sqlx::migrate! does not notice new files by itself.
    println!("cargo:rerun-if-changed=migrations");
    // A release build must pick up new screens. A debug build reads them while it runs.
    if std::env::var("PROFILE").is_ok_and(|profile| profile == "release") {
        println!("cargo:rerun-if-changed=../../web/on-call/dist");
    }
}
