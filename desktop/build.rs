//! Windows: the app's icon and its manifest (administrator rights for the hosts file, the browser
//! policies and closing blocked apps; per-monitor DPI), the same as the Tauri app's.

fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=../src-tauri/app.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile_for("app.rc", ["clockmanage-egui"], embed_resource::NONE).manifest_required().expect("app.rc");
    }
}
