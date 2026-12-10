//! Another renderer's GPU, lent to the stage: a window that draws with
//! wgpu (Blitz's Vello on a phone) hands its device over, and the stage
//! draws into a texture that window samples where it is. No picture comes
//! back to the CPU, and none goes up again.
//!
//! Bevy asks its own device for everything the adapter has
//! (`WgpuSettingsPriority::Functionality`); a device lent to it must have
//! been asked for the same, so [`SharedGpu::wants`] says what that is,
//! for the window to ask before it makes its device.

use bevy::render::renderer::{RenderAdapter, RenderAdapterInfo, RenderDevice, RenderInstance, RenderQueue};
use bevy::render::settings::RenderCreation;

/// A wgpu device and what made it, lent by the renderer that owns it.
#[derive(Clone)]
pub struct SharedGpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

impl std::fmt::Debug for SharedGpu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedGpu").field("adapter", &self.adapter.get_info().name).finish_non_exhaustive()
    }
}

impl SharedGpu {
    /// What Bevy's render plugin starts on instead of making a device.
    #[must_use]
    pub fn render_creation(&self) -> RenderCreation {
        RenderCreation::manual(
            RenderDevice::from(self.device.clone()),
            RenderQueue::new(self.queue.clone()),
            RenderAdapterInfo::new(self.adapter.get_info()),
            RenderAdapter::new(self.adapter.clone()),
            RenderInstance::new(self.instance.clone()),
        )
    }

    /// The features and limits a device lent to the stage must have been
    /// asked for: the default adapter's, as Bevy would ask (all it has but
    /// mappable primary buffers, which cost on a discrete GPU). `None`: no
    /// adapter here.
    #[must_use]
    pub fn wants() -> Option<(wgpu::Features, wgpu::Limits)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle().with_env());
        let adapter = bevy::tasks::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
        let mut features = adapter.features();
        features.remove(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS);
        Some((features, adapter.limits()))
    }
}
