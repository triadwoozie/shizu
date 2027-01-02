//! Linux zero-copy DMA-BUF texture import & GPU-to-GPU blit (`cef::on_accelerated_paint` -> Vulkan -> `wgpu 30`).
//! Eliminates the GPU -> CPU -> GPU `on_paint` readback copy while preserving full implicit/foreign-queue
//! synchronization so WebGL/CSS/video render crisp and tear-free at native refresh rate.

use std::ffi::CStr;
use std::os::unix::io::{AsRawFd, FromRawFd, OwnedFd, RawFd};

use ash::vk;
use egui_wgpu::wgpu;
use egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupExisting};

/// A dup'd single-plane BGRA8 Linux DMA-BUF frame handed off from CEF's `on_accelerated_paint`.
#[derive(Debug)]
pub struct DmabufFrame {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub offset: u64,
    pub modifier: u64,
    pub fd: OwnedFd,
}

impl DmabufFrame {
    /// Duplicates `raw_fd` immediately (CEF closes its original fd after `on_accelerated_paint`).
    #[must_use]
    pub fn dup_from_raw(
        raw_fd: RawFd,
        width: u32,
        height: u32,
        stride: u32,
        offset: u64,
        modifier: u64,
    ) -> Option<Self> {
        if raw_fd < 0 || width == 0 || height == 0 {
            return None;
        }
        // SAFETY: `raw_fd` is validated non-negative and borrowed from CEF's `OnAcceleratedPaint`.
        let dup_fd = unsafe { libc::dup(raw_fd) };
        if dup_fd < 0 {
            return None;
        }
        Some(Self {
            width,
            height,
            stride,
            offset,
            modifier,
            // SAFETY: `dup_fd` is a fresh unique fd returned by `libc::dup` above.
            fd: unsafe { OwnedFd::from_raw_fd(dup_fd) },
        })
    }
}

/// Reusable Vulkan command pool/buffer/fence for GPU-to-GPU DMA-BUF copies.
struct BlitState {
    queue_family: u32,
    has_foreign_queue: bool,
    mem_props: vk::PhysicalDeviceMemoryProperties,
    cmd_pool: vk::CommandPool,
    cmd_buf: vk::CommandBuffer,
    fence: vk::Fence,
}

static BLIT_STATE: std::sync::OnceLock<std::sync::Mutex<Option<BlitState>>> =
    std::sync::OnceLock::new();

/// Attempts to create a `WgpuConfiguration` backed by a Vulkan device with
/// `VK_KHR_external_memory_fd` and `VK_EXT_image_drm_format_modifier` enabled.
/// Returns `(config, true)` on success or `(WgpuConfiguration::default(), false)` to fall back cleanly.
pub fn try_create_dmabuf_wgpu_config() -> (WgpuConfiguration, bool) {
    match create_dmabuf_wgpu_setup() {
        Ok(existing) => {
            let mut cfg = WgpuConfiguration::default();
            cfg.wgpu_setup = WgpuSetup::Existing(existing);
            (cfg, true)
        }
        Err(err) => {
            eprintln!("[shizu] DMA-BUF zero-copy unavailable ({err}); falling back to on_paint");
            (WgpuConfiguration::default(), false)
        }
    }
}

fn create_dmabuf_wgpu_setup() -> Result<WgpuSetupExisting, String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });

    // Prefer a real hardware GPU over software llvmpipe/CPU adapters.
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN));
    let adapter = adapters
        .into_iter()
        .max_by_key(|a| match a.get_info().device_type {
            wgpu::DeviceType::DiscreteGpu => 4,
            wgpu::DeviceType::IntegratedGpu => 3,
            wgpu::DeviceType::VirtualGpu => 2,
            wgpu::DeviceType::Other => 1,
            wgpu::DeviceType::Cpu => 0,
        })
        .ok_or_else(|| "no Vulkan adapter found".to_owned())?;

    if adapter.get_info().device_type == wgpu::DeviceType::Cpu {
        return Err("only software CPU Vulkan adapter available".to_owned());
    }

    let features = wgpu::Features::default();
    let limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());

    let (device, queue, queue_family, has_foreign_queue, mem_props, cmd_pool, cmd_buf, fence) = unsafe {
        let hal_adapter = adapter
            .as_hal::<wgpu_hal::api::Vulkan>()
            .ok_or_else(|| "adapter is not Vulkan".to_owned())?;

        let raw_instance = hal_adapter.shared_instance().raw_instance();
        let phys = hal_adapter.raw_physical_device();
        let mem_props = raw_instance.get_physical_device_memory_properties(phys);

        let avail_exts = raw_instance
            .enumerate_device_extension_properties(phys)
            .map_err(|e| format!("enumerate_device_extension_properties failed: {e}"))?;
        let has_ext = |target: &CStr| {
            avail_exts
                .iter()
                .any(|p| p.extension_name_as_c_str().ok() == Some(target))
        };

        let ext_mem_fd = ash::khr::external_memory_fd::NAME;
        let ext_drm_mod = ash::ext::image_drm_format_modifier::NAME;
        let ext_foreign = ash::ext::queue_family_foreign::NAME;
        if !has_ext(ext_mem_fd) || !has_ext(ext_drm_mod) {
            return Err(
                "missing VK_KHR_external_memory_fd or VK_EXT_image_drm_format_modifier".to_owned(),
            );
        }
        let has_foreign_queue = has_ext(ext_foreign);

        let mut enabled_exts: Vec<&'static CStr> = hal_adapter.required_device_extensions(features);
        for extra in [ext_mem_fd, ext_drm_mod] {
            if !enabled_exts.contains(&extra) {
                enabled_exts.push(extra);
            }
        }
        if has_foreign_queue && !enabled_exts.contains(&ext_foreign) {
            enabled_exts.push(ext_foreign);
        }

        let mut phd_features = hal_adapter.physical_device_features(&enabled_exts, features);
        let qf_props = raw_instance.get_physical_device_queue_family_properties(phys);
        let family_index = qf_props
            .iter()
            .position(|q| q.queue_flags.contains(vk::QueueFlags::GRAPHICS))
            .ok_or_else(|| "no Vulkan graphics queue family".to_owned())?
            as u32;

        let queue_priorities = [1.0f32];
        let queue_info = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(family_index)
            .queue_priorities(&queue_priorities)];

        let ext_ptrs: Vec<*const std::os::raw::c_char> =
            enabled_exts.iter().map(|c| c.as_ptr()).collect();

        let mut device_info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queue_info)
            .enabled_extension_names(&ext_ptrs);
        device_info = phd_features.add_to_device_create(device_info);

        let raw_device = raw_instance
            .create_device(phys, &device_info, None)
            .map_err(|e| format!("vkCreateDevice failed: {e}"))?;

        let pool_info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(family_index)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        let cmd_pool = raw_device
            .create_command_pool(&pool_info, None)
            .map_err(|e| format!("vkCreateCommandPool failed: {e}"))?;
        let alloc_info = vk::CommandBufferAllocateInfo::default()
            .command_pool(cmd_pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        let cmd_buf = raw_device
            .allocate_command_buffers(&alloc_info)
            .map_err(|e| format!("vkAllocateCommandBuffers failed: {e}"))?[0];
        let fence = raw_device
            .create_fence(&vk::FenceCreateInfo::default(), None)
            .map_err(|e| format!("vkCreateFence failed: {e}"))?;

        let open_device = hal_adapter
            .device_from_raw(
                raw_device,
                None,
                &enabled_exts,
                features,
                &limits,
                &wgpu::MemoryHints::Performance,
                family_index,
                0,
            )
            .map_err(|e| format!("device_from_raw failed: {e}"))?;

        let (device, queue) = adapter
            .create_device_from_hal::<wgpu_hal::api::Vulkan>(
                open_device,
                &wgpu::DeviceDescriptor {
                    label: Some("shizu_dmabuf_device"),
                    required_features: features,
                    required_limits: limits,
                    experimental_features: wgpu::ExperimentalFeatures::disabled(),
                    memory_hints: wgpu::MemoryHints::Performance,
                    trace: wgpu::Trace::Off,
                },
            )
            .map_err(|e| format!("create_device_from_hal failed: {e}"))?;

        (
            device,
            queue,
            family_index,
            has_foreign_queue,
            mem_props,
            cmd_pool,
            cmd_buf,
            fence,
        )
    };

    let _ = BLIT_STATE.set(std::sync::Mutex::new(Some(BlitState {
        queue_family,
        has_foreign_queue,
        mem_props,
        cmd_pool,
        cmd_buf,
        fence,
    })));

    eprintln!(
        "[shizu] Zero-copy DMA-BUF Vulkan enabled on {} (foreign_queue={has_foreign_queue})",
        adapter.get_info().name
    );
    Ok(WgpuSetupExisting {
        instance,
        adapter,
        device,
        queue,
    })
}

/// Waits for Linux implicit `dma_resv` writer fences on the DMA-BUF fd to signal.
fn wait_dmabuf_implicit_sync(fd: RawFd, timeout_ms: i32) {
    let mut pfd = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    unsafe {
        let _ = libc::poll(&mut pfd, 1, timeout_ms);
    }
}

/// Imports a single-plane BGRA8 Linux DMA-BUF frame, acquires it across the foreign queue
/// boundary (`VK_QUEUE_FAMILY_FOREIGN_EXT`), and GPU-copies it into `dst` (zero CPU readback).
pub fn copy_dmabuf_to_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &DmabufFrame,
    dst: &wgpu::Texture,
    dst_is_fresh: bool,
) -> Result<(), String> {
    if frame.width == 0 || frame.height == 0 {
        return Ok(());
    }
    let t0 = std::time::Instant::now();
    // Wait for Chromium's GPU writer on the kernel dma_resv fence before reading the surface.
    wait_dmabuf_implicit_sync(frame.fd.as_raw_fd(), 50);
    let t_poll = t0.elapsed();

    let Some(state_cell) = BLIT_STATE.get() else {
        return Err("DMA-BUF blit state not initialized".to_owned());
    };
    let mut state_guard = state_cell
        .lock()
        .map_err(|_| "DMA-BUF blit state poisoned".to_owned())?;
    let Some(bs) = state_guard.as_mut() else {
        return Err("DMA-BUF blit state empty".to_owned());
    };

    // Duplicate the fd for Vulkan (Vulkan takes ownership of the fd passed to vkAllocateMemory).
    let import_fd = unsafe { libc::dup(frame.fd.as_raw_fd()) };
    if import_fd < 0 {
        return Err("libc::dup failed".to_owned());
    }

    unsafe {
        let hal_device = device.as_hal::<wgpu_hal::api::Vulkan>().ok_or_else(|| {
            libc::close(import_fd);
            "device is not Vulkan".to_owned()
        })?;
        let hal_queue = queue.as_hal::<wgpu_hal::api::Vulkan>().ok_or_else(|| {
            libc::close(import_fd);
            "queue is not Vulkan".to_owned()
        })?;
        let dst_hal = dst.as_hal::<wgpu_hal::api::Vulkan>().ok_or_else(|| {
            libc::close(import_fd);
            "dst texture is not Vulkan".to_owned()
        })?;

        let raw_device = hal_device.raw_device();
        let dst_vk_image = dst_hal.raw_handle();

        // DRM_FORMAT_MOD_INVALID (0x00ffffffffffffff) means implicit/unspecified modifier.
        const DRM_FORMAT_MOD_INVALID: u64 = 0x00ff_ffff_ffff_ffff;
        let use_explicit_mod = frame.modifier != DRM_FORMAT_MOD_INVALID;

        let plane_layout = [vk::SubresourceLayout {
            offset: frame.offset,
            size: 0,
            row_pitch: frame.stride as u64,
            array_pitch: 0,
            depth_pitch: 0,
        }];
        let mut drm_mod_info = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default()
            .drm_format_modifier(frame.modifier)
            .plane_layouts(&plane_layout);
        let mut ext_mem_img = vk::ExternalMemoryImageCreateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);

        let mut image_info = vk::ImageCreateInfo::default()
            .push_next(&mut ext_mem_img)
            .image_type(vk::ImageType::TYPE_2D)
            .format(vk::Format::B8G8R8A8_UNORM)
            .extent(vk::Extent3D {
                width: frame.width,
                height: frame.height,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(if use_explicit_mod {
                vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT
            } else {
                vk::ImageTiling::OPTIMAL
            })
            .usage(vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::SAMPLED)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(if use_explicit_mod {
                vk::ImageLayout::PREINITIALIZED
            } else {
                vk::ImageLayout::UNDEFINED
            });
        if use_explicit_mod {
            image_info = image_info.push_next(&mut drm_mod_info);
        }

        let src_image = raw_device.create_image(&image_info, None).map_err(|e| {
            libc::close(import_fd);
            format!("vkCreateImage (DMA-BUF) failed: {e}")
        })?;

        let mem_req = raw_device.get_image_memory_requirements(src_image);
        let mem_props = &bs.mem_props;
        let Some(mem_type_idx) = (0..mem_props.memory_type_count)
            .find(|&i| {
                (mem_req.memory_type_bits & (1 << i)) != 0
                    && mem_props.memory_types[i as usize]
                        .property_flags
                        .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
            })
            .or_else(|| {
                (0..mem_props.memory_type_count)
                    .find(|&i| (mem_req.memory_type_bits & (1 << i)) != 0)
            })
        else {
            raw_device.destroy_image(src_image, None);
            libc::close(import_fd);
            return Err("no compatible memory type for DMA-BUF".to_owned());
        };

        let mut import_fd_info = vk::ImportMemoryFdInfoKHR::default()
            .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT)
            .fd(import_fd);
        let mut dedicated_info = vk::MemoryDedicatedAllocateInfo::default().image(src_image);
        let alloc_info = vk::MemoryAllocateInfo::default()
            .push_next(&mut import_fd_info)
            .push_next(&mut dedicated_info)
            .allocation_size(mem_req.size)
            .memory_type_index(mem_type_idx);

        let src_memory = raw_device.allocate_memory(&alloc_info, None).map_err(|e| {
            raw_device.destroy_image(src_image, None);
            libc::close(import_fd);
            format!("vkAllocateMemory (DMA-BUF import) failed: {e}")
        })?;

        if let Err(e) = raw_device.bind_image_memory(src_image, src_memory, 0) {
            raw_device.free_memory(src_memory, None);
            raw_device.destroy_image(src_image, None);
            return Err(format!("vkBindImageMemory failed: {e}"));
        }

        let t_import = t0.elapsed();
        // Record & submit foreign-queue acquire + GPU-to-GPU vkCmdCopyImage + dst layout transition.
        let _ = raw_device.reset_command_buffer(bs.cmd_buf, vk::CommandBufferResetFlags::empty());
        let begin_info = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        let record_res = (|| -> Result<(), String> {
            raw_device
                .begin_command_buffer(bs.cmd_buf, &begin_info)
                .map_err(|e| format!("begin_command_buffer: {e}"))?;

            let subresource_range = vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            };

            let src_qf = if bs.has_foreign_queue {
                vk::QUEUE_FAMILY_FOREIGN_EXT
            } else {
                vk::QUEUE_FAMILY_IGNORED
            };
            let dst_qf = if bs.has_foreign_queue {
                bs.queue_family
            } else {
                vk::QUEUE_FAMILY_IGNORED
            };

            // Acquire src image from external producer (GENERAL preserves DCC/tiled metadata!).
            let src_acquire = vk::ImageMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::MEMORY_WRITE)
                .dst_access_mask(vk::AccessFlags::TRANSFER_READ)
                .old_layout(vk::ImageLayout::GENERAL)
                .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .src_queue_family_index(src_qf)
                .dst_queue_family_index(dst_qf)
                .image(src_image)
                .subresource_range(subresource_range);

            let dst_to_copy = vk::ImageMemoryBarrier::default()
                .src_access_mask(if dst_is_fresh {
                    vk::AccessFlags::empty()
                } else {
                    vk::AccessFlags::SHADER_READ
                })
                .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .old_layout(if dst_is_fresh {
                    vk::ImageLayout::UNDEFINED
                } else {
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
                })
                .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(dst_vk_image)
                .subresource_range(subresource_range);

            raw_device.cmd_pipeline_barrier(
                bs.cmd_buf,
                vk::PipelineStageFlags::TOP_OF_PIPE | vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[src_acquire, dst_to_copy],
            );

            let copy_region = vk::ImageCopy {
                src_subresource: vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                },
                src_offset: vk::Offset3D::default(),
                dst_subresource: vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                },
                dst_offset: vk::Offset3D::default(),
                extent: vk::Extent3D {
                    width: frame.width,
                    height: frame.height,
                    depth: 1,
                },
            };
            raw_device.cmd_copy_image(
                bs.cmd_buf,
                src_image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                dst_vk_image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[copy_region],
            );

            let dst_to_read = vk::ImageMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::SHADER_READ)
                .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(dst_vk_image)
                .subresource_range(subresource_range);

            raw_device.cmd_pipeline_barrier(
                bs.cmd_buf,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[dst_to_read],
            );

            raw_device
                .end_command_buffer(bs.cmd_buf)
                .map_err(|e| format!("end_command_buffer: {e}"))?;

            let _ = raw_device.reset_fences(&[bs.fence]);
            let cmd_bufs = [bs.cmd_buf];
            let submit_info = vk::SubmitInfo::default().command_buffers(&cmd_bufs);
            raw_device
                .queue_submit(hal_queue.as_raw(), &[submit_info], bs.fence)
                .map_err(|e| format!("queue_submit: {e}"))?;
            raw_device
                .wait_for_fences(&[bs.fence], true, 2_000_000_000)
                .map_err(|e| format!("wait_for_fences: {e}"))?;
            Ok(())
        })();

        // Always release the temporary imported image handle after GPU copy completes.
        raw_device.destroy_image(src_image, None);
        raw_device.free_memory(src_memory, None);
        let t_total = t0.elapsed();
        static PERF_LOG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *PERF_LOG.get_or_init(|| std::env::var("SHIZU_PERF_LOG").as_deref() == Ok("1")) {
            eprintln!(
                "[shizu-dmabuf] poll={:.2}ms import={:.2}ms gpu_wait={:.2}ms total={:.2}ms",
                t_poll.as_secs_f64() * 1000.0,
                (t_import - t_poll).as_secs_f64() * 1000.0,
                (t_total - t_import).as_secs_f64() * 1000.0,
                t_total.as_secs_f64() * 1000.0,
            );
        }
        let _ = bs.cmd_pool;
        record_res
    }
}
