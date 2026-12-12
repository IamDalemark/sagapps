fn main() {
    // Rebuild sqlx::migrate! when a new migration file is added.
    println!("cargo:rerun-if-changed=migrations");
}
