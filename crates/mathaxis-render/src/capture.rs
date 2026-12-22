//! Dispositivo sin ventana, lectura de texturas y escritura de PNG.

/// Imagen RGBA de 8 bits con alfa sin premultiplicar.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Dispositivo sin ventana. Si no hay GPU se usa el adaptador por software.
pub fn headless() -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let mut last = String::new();
    for force_fallback_adapter in [false, true] {
        let o = wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter,
            ..Default::default()
        };
        let adapter = match pollster::block_on(instance.request_adapter(&o)) {
            Ok(a) => a,
            Err(e) => {
                last = e.to_string();
                continue;
            }
        };
        match pollster::block_on(adapter.request_device(&device_descriptor(&adapter))) {
            Ok((d, q)) => return Ok((adapter, d, q)),
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}

/// Mismos límites con ventana y sin ella.
pub fn device_descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    wgpu::DeviceDescriptor {
        label: Some("mathaxis"),
        required_limits: adapter.limits(),
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        ..Default::default()
    }
}

/// Copia a memoria los píxeles de una textura, sin relleno entre filas.
pub fn read(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    t: &wgpu::Texture,
) -> Result<Vec<u8>, String> {
    let (w, h) = (t.width(), t.height());
    let bytes = t.format().block_copy_size(None).unwrap_or(4);
    let stride = (w * bytes).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("mathaxis read"),
        size: u64::from(stride) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        t.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        t.size(),
    );
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        // El receptor solo desaparece si esta función ya terminó.
        let _ = tx.send(r);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| e.to_string())?;
    rx.recv()
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let data = buffer
        .slice(..)
        .get_mapped_range()
        .map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity((w * h * bytes) as usize);
    for row in data.chunks(stride as usize) {
        out.extend_from_slice(&row[..(w * bytes) as usize]);
    }
    Ok(out)
}

impl Image {
    /// A partir de píxeles con alfa premultiplicado.
    pub fn from_premultiplied(width: u32, height: u32, mut rgba: Vec<u8>) -> Image {
        for p in rgba.as_chunks_mut::<4>().0 {
            let a = p[3] as u32;
            if a > 0 && a < 255 {
                for c in &mut p[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        Image {
            width,
            height,
            rgba,
        }
    }

    pub fn png(&self) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, self.width, self.height);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(&self.rgba).map_err(|e| e.to_string())?;
        w.finish().map_err(|e| e.to_string())?;
        Ok(out)
    }
}
