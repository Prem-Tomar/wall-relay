use slint::ComponentHandle;

slint::slint! {
    export component WallRelay inherits Window {
        title: "WallRelay";
        preferred-width: 980px;
        preferred-height: 680px;
    }
}

fn main() -> Result<(), slint::PlatformError> {
    WallRelay::new()?.run()
}
