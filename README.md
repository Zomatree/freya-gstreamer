# Freya-GStreamer

Video component powered by GStreamer.

```rs
fn app() -> impl IntoElement {
    let source = use_hook(|| {
        VideoSource::new(
            "https://example.com/video.mp4".to_string(),
            VideoSourceOptions::new().autostart(true)
        )
    });

    VideoPlayer::new(source)
}
```