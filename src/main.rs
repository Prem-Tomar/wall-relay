use slint::ComponentHandle;
slint::slint! {
    #[edition = "1.19"]
    export { WallRelay, Monitor, Tile } from "ui/main.slint";
}
fn main() -> Result<(), slint::PlatformError> {
    WallRelay::new()?.run()
}
