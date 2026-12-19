use bytes::{Bytes, BytesMut};
use freya::elements::image::ImageHandle;
use freya::engine::prelude::AlphaType;
use freya::prelude::{State, spawn};
use generational_box::GenerationalRefMut;
use gstreamer::{self as gst, MessageView, Pipeline, SeekFlags};
use gstreamer_app as gst_app;
use gstreamer_app::prelude::*;
use gstreamer_video::VideoMeta;
use std::cell::RefMut;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use yuv::{YuvBiPlanarImage, YuvConversionMode, YuvRange, YuvStandardMatrix};

/// Options for how the source is played.
///
/// The source will start paused unless set to autostart with [`Self::autostart`].
#[derive(Debug, PartialEq, Clone, Copy, Default)]
pub struct VideoSourceOptions {
    pub autostart: bool,
    pub looping: bool,
    pub muted: bool,
}

impl VideoSourceOptions {
    /// Creates a new [`VideoSourceOptions`] with the default values.
    pub fn new() -> Self {
        Self::default()
    }

    /// automatically start the video once created.
    pub fn autostart(mut self, autostart: bool) -> Self {
        self.autostart = autostart;
        self
    }

    /// Once the video finishes the video will seek back to the start and play again.
    pub fn looping(mut self, looping: bool) -> Self {
        self.looping = looping;
        self
    }

    /// If the video should play any audio tracks if there any.
    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }
}

/// A position in a video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VideoPosition {
    /// Duration since the start of the video, this is not a precise value.
    Time(Duration),
    /// An exact frame number.
    Frame(u64),
}

impl From<Duration> for VideoPosition {
    fn from(value: Duration) -> Self {
        Self::Time(value)
    }
}

impl From<u64> for VideoPosition {
    fn from(value: u64) -> Self {
        Self::Frame(value)
    }
}

enum VideoEvent {
    Pipeline {
        pipeline: Pipeline,
        width: u32,
        height: u32,
        framerate: f64,
        has_audio: bool,
    },
    Frame(Option<ImageHandle>),
}

#[derive(Clone)]
struct VideoSourceInner {
    pub frame: Option<ImageHandle>,
    pub pipeline: Option<Pipeline>,
    pub duration: Duration,
    pub width: u32,
    pub height: u32,
    pub framerate: f64,
    pub has_audio: bool,
    pub alive: Arc<AtomicBool>,
    pub is_eos: Arc<AtomicBool>,
}

#[derive(Clone)]
pub struct VideoSource {
    pub uri: String,

    inner: State<VideoSourceInner>,
}

impl PartialEq for VideoSource {
    fn eq(&self, other: &Self) -> bool {
        self.uri == other.uri
    }
}

impl Drop for VideoSourceInner {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::SeqCst);
    }
}

impl VideoSource {
    pub fn new(uri: String, options: VideoSourceOptions) -> Self {
        gst::init().unwrap();
        let pipeline = format!(
            "playbin uri=\"{uri}\" video-sink=\"videoscale ! videoconvert ! appsink name=freya_video drop=true caps=video/x-raw,format=NV12,pixel-aspect-ratio=1/1\"",
        );

        let (tx, rx) = async_channel::unbounded();

        let alive = Arc::new(AtomicBool::new(true));
        let is_eos = Arc::new(AtomicBool::new(false));

        std::thread::spawn({
            let tx = tx.clone();
            let alive = alive.clone();
            let is_eos = is_eos.clone();

            move || {
                let pipeline = gst::parse::launch(pipeline.as_ref())
                    .unwrap()
                    .downcast::<gst::Pipeline>()
                    .unwrap();

                let video_sink: gst::Element = pipeline.property("video-sink");
                let pad = video_sink.pads().first().cloned().unwrap();
                let pad = pad.dynamic_cast::<gst::GhostPad>().unwrap();
                let bin = pad
                    .parent_element()
                    .unwrap()
                    .downcast::<gst::Bin>()
                    .unwrap();
                let video_sink = bin.by_name("freya_video").unwrap();
                let video_sink = video_sink.downcast::<gst_app::AppSink>().unwrap();

                let pad = video_sink.pads().first().cloned().unwrap();

                if options.autostart {
                    pipeline.set_state(gst::State::Playing).unwrap();
                } else {
                    pipeline.set_state(gst::State::Paused).unwrap();
                };

                pipeline.set_property("mute", options.muted);

                pipeline.state(gst::ClockTime::from_seconds(5)).0.unwrap();
                let caps = pad.current_caps().unwrap();
                let s = caps.structure(0).unwrap();
                let width = s.get::<i32>("width").unwrap() as u32;
                let height = s.get::<i32>("height").unwrap() as u32;
                let framerate = s.get::<gst::Fraction>("framerate").unwrap();
                let framerate = framerate.numer() as f64 / framerate.denom() as f64;
                let has_audio = pipeline.property::<i32>("n-audio") != 0;

                if tx.send_blocking(VideoEvent::Pipeline {
                    pipeline: pipeline.clone(),
                    width,
                    height,
                    framerate,
                    has_audio,
                }).is_err() {
                    return;
                }

                if framerate.is_nan()
                    || framerate.is_infinite()
                    || framerate < 0.0
                    || framerate.abs() < f64::EPSILON
                {
                    let _ = pipeline.set_state(gst::State::Null);
                    return;
                }

                let bus = pipeline.bus().unwrap();

                let sleep = 1. / framerate;
                let mut bytes = BytesMut::new();

                while alive.load(Ordering::Acquire) {
                    while let Some(msg) = bus.timed_pop(gst::ClockTime::from_seconds(0)) {
                        match msg.view() {
                            MessageView::Eos(_) => {
                                if options.looping {
                                    is_eos.store(false, Ordering::SeqCst);
                                    pipeline.set_state(gst::State::Playing).unwrap();
                                    pipeline
                                        .seek(
                                            1.,
                                            SeekFlags::FLUSH,
                                            gstreamer::SeekType::Set,
                                            gst::GenericFormattedValue::from(
                                                gst::format::Default::from_u64(0),
                                            ),
                                            gstreamer::SeekType::Set,
                                            gst::format::Default::NONE,
                                        )
                                        .unwrap();
                                } else {
                                    is_eos.store(true, Ordering::SeqCst);
                                }
                            }
                            MessageView::Error(err) => {
                                let debug = err.debug().unwrap_or_default();
                                log::error!(
                                    "gstreamer error from {:?}: {} ({debug})",
                                    err.src(),
                                    err.error()
                                );
                            }
                            _ => {}
                        }
                    }

                    if is_eos.load(Ordering::Acquire) {
                        std::thread::sleep(Duration::from_secs_f64(sleep));
                        continue;
                    }

                    if let Err(err) = (|bytes: &mut BytesMut| -> Result<(), gst::FlowError> {
                        let sample =
                            if pipeline.state(gst::ClockTime::ZERO).1 != gst::State::Playing {
                                video_sink.try_pull_preroll(gst::ClockTime::from_seconds_f64(sleep))
                            } else {
                                video_sink.try_pull_sample(gst::ClockTime::from_seconds_f64(sleep))
                            };

                        let Some(sample) = sample else { return Ok(()) };

                        let buffer = sample.buffer().ok_or(gst::FlowError::Error)?;

                        let frame_guard = buffer.map_readable().unwrap();
                        let stride = buffer
                            .meta::<VideoMeta>()
                            .map(|meta| meta.stride()[0] as u32)
                            .unwrap_or(width);

                        bytes.resize(width as usize * height as usize * 16, 0);

                        if yuv::yuv_nv12_to_rgba(
                            &YuvBiPlanarImage {
                                y_plane: &frame_guard,
                                y_stride: stride,
                                uv_plane: &frame_guard.as_slice()
                                    [height as usize * stride as usize..],
                                uv_stride: stride,
                                width,
                                height,
                            },
                            &mut *bytes,
                            width * 4,
                            YuvRange::Limited,
                            YuvStandardMatrix::Bt601,
                            YuvConversionMode::Balanced,
                        )
                        .is_ok()
                        {
                            let image = ImageHandle::from_rgba(
                                width,
                                height,
                                Bytes::copy_from_slice(&*bytes),
                                AlphaType::Opaque,
                            );

                            let _ = tx.send_blocking(VideoEvent::Frame(image));
                        }

                        Ok(())
                    })(&mut bytes)
                    {
                        if err != gst::FlowError::Eos {
                            log::error!("Error pulling frame: {err:?}")
                        }
                    }
                };

                pipeline.set_state(gst::State::Null).unwrap();
            }
        });

        let mut inner = State::create(VideoSourceInner {
            frame: None,
            pipeline: None,
            duration: Duration::from_secs(0),
            width: 0,
            height: 0,
            framerate: 0.,
            has_audio: false,
            alive,
            is_eos,
        });

        spawn(async move {
            while let Ok(event) = rx.recv().await {
                match event {
                    VideoEvent::Pipeline {
                        pipeline,
                        width,
                        height,
                        framerate,
                        has_audio,
                    } => {
                        let mut inner = inner.write();
                        inner.duration = Duration::from_nanos(
                            pipeline
                                .query_duration::<gst::ClockTime>()
                                .map(|duration| duration.nseconds())
                                .unwrap_or(0),
                        );
                        inner.pipeline = Some(pipeline);
                        inner.width = width;
                        inner.height = height;
                        inner.framerate = framerate;
                        inner.has_audio = has_audio;
                    }
                    VideoEvent::Frame(frame) => inner.write().frame = frame,
                }
            }
        });

        Self { uri, inner }
    }

    pub fn position(&self) -> Duration {
        Duration::from_nanos(
            self.inner
                .read()
                .pipeline
                .as_ref()
                .and_then(|p| p.query_position::<gst::ClockTime>())
                .map_or(0, |pos| pos.nseconds()),
        )
    }

    pub fn duration(&self) -> Duration {
        self.inner.read().duration
    }

    pub fn height(&self) -> u32 {
        self.inner.read().height
    }

    pub fn width(&self) -> u32 {
        self.inner.read().width
    }

    pub fn framerate(&self) -> f64 {
        self.inner.read().framerate
    }

    pub fn pipeline(&self) -> Option<Pipeline> {
        self.inner.read().pipeline.clone()
    }

    pub fn pipeline_mut(&mut self) -> GenerationalRefMut<RefMut<'_, Option<Pipeline>>> {
        self.inner
            .write()
            .map(|p| RefMut::map(p, |p| &mut p.pipeline))
    }

    pub fn pause(&mut self) {
        if let Some(pipeline) = &mut self.inner.write().pipeline {
            pipeline.set_state(gst::State::Paused).unwrap();
        };
    }

    pub fn play(&mut self) {
        if self.is_eos() {
            let _ = self.seek(VideoPosition::Frame(0), true);
        }

        if let Some(pipeline) = &mut self.inner.write().pipeline {
            pipeline.set_state(gst::State::Playing).unwrap();
        }
    }

    pub fn paused(&self) -> bool {
        self.inner
            .read()
            .pipeline
            .as_ref()
            .is_some_and(|p| p.current_state() == gst::State::Paused)
    }

    pub fn set_volume(&mut self, volume: f64) {
        if let Some(pipeline) = &mut self.inner.write().pipeline {
            pipeline.set_property("volume", volume);
        };
    }

    pub fn volume(&self) -> f64 {
        self.inner
            .read()
            .pipeline
            .as_ref()
            .map(|p| p.property("volume"))
            .unwrap_or(0.)
    }

    pub fn set_muted(&mut self, muted: bool) {
        if let Some(pipeline) = &mut self.inner.write().pipeline {
            pipeline.set_property("mute", muted);
        };
    }

    pub fn muted(&self) -> bool {
        self.inner
            .read()
            .pipeline
            .as_ref()
            .map(|p| p.property("mute"))
            .unwrap_or(true)
    }

    pub fn has_audio(&self) -> bool {
        self.inner.read().has_audio
    }

    pub fn current_frame(&self) -> Option<ImageHandle> {
        self.inner.read().frame.clone()
    }

    pub fn is_eos(&self) -> bool {
        let inner = self.inner.read();

        inner.pipeline.is_none() || inner.is_eos.load(Ordering::Acquire)
    }

    pub fn seek(&mut self, position: impl Into<VideoPosition>, accurate: bool) {
        let position = position.into();
        let mut inner = self.inner.write();

        inner.is_eos.store(false, Ordering::SeqCst);

        if let Some(pipeline) = &mut inner.pipeline {
            let _ = match position {
                VideoPosition::Time(duration) => pipeline.seek(
                    1.0,
                    gst::SeekFlags::FLUSH
                        | if accurate {
                            gst::SeekFlags::ACCURATE
                        } else {
                            gst::SeekFlags::empty()
                        },
                    gst::SeekType::Set,
                    gst::ClockTime::from_nseconds(duration.as_nanos() as _),
                    gst::SeekType::Set,
                    gst::ClockTime::NONE,
                ),
                VideoPosition::Frame(frame) => pipeline.seek(
                    1.0,
                    gst::SeekFlags::FLUSH
                        | if accurate {
                            gst::SeekFlags::ACCURATE
                        } else {
                            gst::SeekFlags::empty()
                        },
                    gst::SeekType::Set,
                    gst::format::Default::from_u64(frame),
                    gst::SeekType::Set,
                    gst::format::Default::NONE,
                )
            };
        };
    }
}
