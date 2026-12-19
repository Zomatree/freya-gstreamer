use freya::prelude::*;
use freya_gstreamer::{VideoSourceOptions, VideoPlayer, VideoSource};

fn main() {
    launch(LaunchConfig::new().with_window(WindowConfig::new(app)))
}

fn app() -> impl IntoElement {
    let source = use_hook(|| {
        VideoSource::new(
            "https://rpc.gifbox.me/media/post/smGy30kWfDtNbJyWRnq8a/mp4".to_string(),
            VideoSourceOptions::new().autostart(true)
        )
    });

    VideoPlayer::new(source)
}
