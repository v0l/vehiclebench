use std::sync::OnceLock;

use eframe::egui_wgpu::{WgpuSetup, WgpuSetupExisting, wgpu};
use egui_kittest::HarnessBuilder;
use egui_kittest::wgpu::{WgpuTestRenderer, create_render_state, default_wgpu_setup};

static SHARED: OnceLock<WgpuSetupExisting> = OnceLock::new();

fn shared() -> WgpuSetupExisting {
    SHARED
        .get_or_init(|| {
            let mut setup = default_wgpu_setup();
            if let WgpuSetup::CreateNew(create) = &mut setup {
                create.instance_descriptor.backends = if cfg!(windows) {
                    wgpu::Backends::DX12
                } else {
                    wgpu::Backends::VULKAN
                };
            }
            let state = create_render_state(setup, eframe::egui_wgpu::RendererOptions::PREDICTABLE);
            WgpuSetupExisting {
                instance: state.instance.clone(),
                adapter: state.adapter.clone(),
                device: state.device.clone(),
                queue: state.queue.clone(),
            }
        })
        .clone()
}

pub fn with_shared_device<S>(builder: HarnessBuilder<S>) -> HarnessBuilder<S> {
    builder.renderer(WgpuTestRenderer::from_setup(WgpuSetup::Existing(shared())))
}
