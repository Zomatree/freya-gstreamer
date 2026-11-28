use freya::elements::image::ImageData;
use freya::prelude::{
    AccessibilityData, AccessibilityExt, AccessibilityRole, ChildrenExt, Component, ContainerExt,
    ContainerWithContentExt, DecorationExt, EffectData, EffectExt, Element, EventHandlers,
    EventHandlersExt, ImageExt, IntoElement, LayoutData, LayoutExt, StyleExt, StyleState,
    image, rect,
};
use crate::*;

#[derive(PartialEq)]
pub struct VideoPlayer {
    source: VideoSource,
    layout: LayoutData,
    image_data: ImageData,
    style: StyleState,
    effect: EffectData,
    event_handlers: EventHandlers,
    accessibility: AccessibilityData,
    children: Vec<Element>,
}

impl LayoutExt for VideoPlayer {
    fn layout_mut(&mut self) -> &mut LayoutData {
        &mut self.layout
    }
}

impl ContainerExt for VideoPlayer {}

impl ImageExt for VideoPlayer {
    fn image_data_mut(&mut self) -> &mut ImageData {
        &mut self.image_data
    }
}

impl StyleExt for VideoPlayer {
    fn style_mut(&mut self) -> &mut StyleState {
        &mut self.style
    }
}

impl DecorationExt for VideoPlayer {}

impl EffectExt for VideoPlayer {
    fn effect_mut(&mut self) -> &mut EffectData {
        &mut self.effect
    }
}

impl EventHandlersExt for VideoPlayer {
    fn event_handlers_mut(&mut self) -> &mut EventHandlers {
        &mut self.event_handlers
    }
}

impl AccessibilityExt for VideoPlayer {
    fn accessibility_data_mut(&mut self) -> &mut AccessibilityData {
        &mut self.accessibility
    }
}

impl ChildrenExt for VideoPlayer {
    fn children_mut(&mut self) -> &mut Vec<Element> {
        &mut self.children
    }
}

impl ContainerWithContentExt for VideoPlayer {}

impl VideoPlayer {
    pub fn new(source: VideoSource) -> Self {
        let mut accessibility = AccessibilityData::default();
        accessibility.builder.set_role(AccessibilityRole::Video);

        Self {
            source,
            layout: LayoutData::default(),
            image_data: ImageData::default(),
            style: StyleState::default(),
            effect: EffectData::default(),
            event_handlers: EventHandlers::default(),
            accessibility,
            children: Vec::new(),
        }
    }
}

impl Component for VideoPlayer {
    fn render(&self) -> impl freya::prelude::IntoElement {
        if let Some(handle) = self.source.current_frame() {
            image(handle)
                .layout(self.layout.clone())
                .image_data(self.image_data.clone())
                .style(self.style.clone())
                .effect(self.effect.clone())
                .event_handlers(self.event_handlers.clone())
                .accessibility(self.accessibility.clone())
                .children(self.children.clone())
                .into_element()
        } else {
            rect()
                .layout(self.layout.clone())
                .style(self.style.clone())
                .effect(self.effect.clone())
                .event_handlers(self.event_handlers.clone())
                .accessibility(self.accessibility.clone())
                .children(self.children.clone())
                .into_element()
        }
    }
}
