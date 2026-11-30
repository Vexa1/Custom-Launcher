//! How much RAM the launcher's rebuildable caches may hold, and what to drop when they do not.
//!
//! Card thumbnails, Game Store pictures, gallery pictures, video preview frames and the 3D
//! avatar scene can all be fetched or decoded again, so all of them are budgeted:
//! [`TOTAL_CAP_BYTES`] is a hard ceiling, and [`TRAY_CAP_BYTES`] is what may stay decoded
//! while the window is tucked into the menu bar. The planning here is pure arithmetic, so
//! `vm-tests` can push megabytes through it on a host with no GPU.

/// Ceiling for every rebuildable image cache together on a machine with plenty of RAM:
/// uploaded textures, decoded pixels waiting for upload, decoded video frames, the 3D avatar
/// scene and the profile shelf. Small machines get a smaller ceiling - see
/// [`total_cap_for_memory`].
pub const TOTAL_CAP_BYTES: usize = 192 * 1024 * 1024;

/// The card lane's share of that ceiling on a machine with plenty of RAM: 64 MB holds roughly
/// 450 256x144 RGBA cards. Small machines get a smaller lane - see [`card_cap_for_memory`].
pub const CARD_CAP_BYTES: usize = 64 * 1024 * 1024;

/// Room the video preview keeps inside the ceiling: one 320x180, 96-frame preview is 21.1 MB
/// of decoded `ColorImage`s. Rounded up to 24 MB so a preview with a different aspect ratio
/// still fits without borrowing from the card lane.
pub const VIDEO_RESERVE_BYTES: usize = 24 * 1024 * 1024;

/// Room the upload queue keeps: [`crate::thumb_pipeline::MAX_PENDING_IMAGES`] decoded 256x144
/// cards is 6.75 MB. Rounded up to 8 MB. [`crate::thumb_pipeline::MAX_PENDING_BYTES`]
/// enforces the same number on the queue itself.
pub const PENDING_RESERVE_BYTES: usize = 8 * 1024 * 1024;

/// Room for the gallery, pass, headshot and inventory lanes. They have their own small caps,
/// but those caps are not part of the card lane; this reserve keeps opening a store or a
/// gallery from pushing a full card lane over the ceiling.
pub const OTHER_TEXTURE_RESERVE_BYTES: usize = 8 * 1024 * 1024;

const GIB: u64 = 1024 * 1024 * 1024;

/// The cache ceiling for a machine with `physical` bytes of RAM.
///
/// A 4-8 GB Mac - every 2012-2015 13" MacBook Pro - gets 64 MB. The launcher, Roblox and
/// macOS then share what is left, and these caches are all rebuildable. 9-16 GB gets 128 MB;
/// larger machines keep the 192 MB ceiling. `None` (an unknown platform) keeps the existing
/// ceiling instead of guessing low and re-downloading pictures on a desktop.
pub fn total_cap_for_memory(physical: Option<u64>) -> usize {
    match physical {
        Some(bytes) if bytes <= 8 * GIB => 64 * 1024 * 1024,
        Some(bytes) if bytes <= 16 * GIB => 128 * 1024 * 1024,
        _ => TOTAL_CAP_BYTES,
    }
}

/// Decoded previews the budget reserves room for on a machine with `physical` RAM: one on a
/// 4-8 GB Mac, two on 9-16 GB, three on a desktop. This is the same upper bound
/// [`crate::telemetry::max_video_cache_for_ram_limit`] applies to the video LRU.
pub fn video_cache_slots_for_memory(physical: Option<u64>) -> usize {
    match physical {
        Some(bytes) if bytes <= 8 * GIB => 1,
        Some(bytes) if bytes <= 16 * GIB => 2,
        _ => 3,
    }
}

/// Bytes [`video_cache_slots_for_memory`] reserves inside the ceiling.
pub fn video_reserve_for_memory(physical: Option<u64>) -> usize {
    VIDEO_RESERVE_BYTES.saturating_mul(video_cache_slots_for_memory(physical))
}

fn is_low_memory(physical: Option<u64>) -> bool {
    physical.is_some_and(|bytes| bytes <= 8 * GIB)
}

/// The card lane's ceiling for a machine with `physical` bytes of RAM.
///
/// The lane is the total ceiling minus what the previews, the upload queue and the smaller
/// texture lanes need: 24 MB on a 4-8 GB Mac, 64 MB on 9-16 GB and above. That keeps a full
/// lane, a cached preview and a pending batch inside the total together, so the budget never
/// has to choose between the page's pictures and re-decoding the preview it just built.
pub fn card_cap_for_memory(physical: Option<u64>) -> usize {
    let total = total_cap_for_memory(physical);
    let reserved = video_reserve_for_memory(physical)
        .saturating_add(PENDING_RESERVE_BYTES)
        .saturating_add(OTHER_TEXTURE_RESERVE_BYTES);
    total.saturating_sub(reserved).min(CARD_CAP_BYTES)
}

/// Physical RAM advertised by the OS, read once.
///
/// `hw.memsize` is a plain 64-bit sysctl that has existed since long before 10.15, and
/// `GetPhysicallyInstalledSystemMemory` is a kernel32 call; neither adds a runtime
/// requirement on Catalina.
pub fn physical_memory_bytes() -> Option<u64> {
    static MEMORY: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *MEMORY.get_or_init(detect_physical_memory)
}

/// The cache ceiling for this machine.
pub fn total_cap_bytes() -> usize {
    total_cap_for_memory(physical_memory_bytes())
}

/// The card lane's ceiling for this machine.
pub fn card_cap_bytes() -> usize {
    card_cap_for_memory(physical_memory_bytes())
}

/// Decoded previews this machine's budget reserves room for.
pub fn video_cache_slots() -> usize {
    video_cache_slots_for_memory(physical_memory_bytes())
}

/// Whether this is an 8 GB-or-less machine, the Intel MacBook Pro target.
pub fn low_memory() -> bool {
    is_low_memory(physical_memory_bytes())
}

#[cfg(target_os = "macos")]
fn detect_physical_memory() -> Option<u64> {
    let mut bytes: u64 = 0;
    let mut size = std::mem::size_of::<u64>();
    let name = b"hw.memsize\0";
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr().cast(),
            (&mut bytes as *mut u64).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0 && bytes > 0).then_some(bytes)
}

#[cfg(windows)]
fn detect_physical_memory() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::GetPhysicallyInstalledSystemMemory;
    let mut kilobytes = 0u64;
    let ok = unsafe { GetPhysicallyInstalledSystemMemory(&mut kilobytes) };
    (ok != 0 && kilobytes > 0).then_some(kilobytes.saturating_mul(1024))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn detect_physical_memory() -> Option<u64> {
    None
}

/// What may stay decoded while the launcher lives in the menu bar. It is dropped when the
/// window is tucked away, so anything above this afterwards is a leak.
pub const TRAY_CAP_BYTES: usize = 40 * 1024 * 1024;

/// Bytes one RGBA image of `width`x`height` takes, on the CPU and on the GPU.
pub const fn texture_bytes(width: usize, height: usize) -> usize {
    width.saturating_mul(height).saturating_mul(4)
}

/// What the tracked caches currently hold, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// Uploaded `TextureHandle`s (their pixel size, not the download size).
    pub thumbnail_textures: usize,
    /// Decoded `ColorImage`s waiting for an upload slot.
    pub pending_images: usize,
    /// Decoded VP8 preview frames.
    pub video_frames: usize,
    /// The 3D avatar's meshes and textures.
    pub avatar_scene: usize,
    /// The profile shelf: each cached profile's real heap bytes plus its LRU entry.
    pub profile: usize,
}

impl Usage {
    pub fn total(self) -> usize {
        self.thumbnail_textures
            .saturating_add(self.pending_images)
            .saturating_add(self.video_frames)
            .saturating_add(self.avatar_scene)
            .saturating_add(self.profile)
    }
}

/// Which caches one enforcement step clears.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub clear_videos: bool,
    pub clear_avatar: bool,
    pub clear_profile: bool,
    pub clear_thumbnails: bool,
}

/// What to drop to get under `cap`, or `None` when already inside it.
///
/// The preview keeps its slot. A decoded video is seconds of network and VP8 work to rebuild,
/// and dropping it while the card lane is full is how a hovered preview used to be cleared and
/// re-decoded every frame. It is dropped only when the video frames and pending uploads
/// cannot fit under `cap` on their own, where no amount of trimming elsewhere would make
/// room. After that, context the user is not looking at goes first: the 3D avatar scene, then
/// the profile shelf, then the page's thumbnails (which take the pending uploads with them).
/// The card lane already reserves preview and upload space, so a full lane never reaches this
/// path on its own.
pub fn plan(usage: Usage, cap: usize) -> Option<Plan> {
    let mut total = usage.total();
    if total <= cap {
        return None;
    }
    let mut plan = Plan::default();
    // Uploads on their way to the GPU are counted with the preview: both are decoded work,
    // and losing either one costs more than a re-download.
    let essential = usage.video_frames.saturating_add(usage.pending_images);
    if essential > cap && usage.video_frames > 0 {
        plan.clear_videos = true;
        total = total.saturating_sub(usage.video_frames);
    }
    if total > cap && usage.avatar_scene > 0 {
        plan.clear_avatar = true;
        total = total.saturating_sub(usage.avatar_scene);
    }
    if total > cap && usage.profile > 0 {
        plan.clear_profile = true;
        total = total.saturating_sub(usage.profile);
    }
    if total > cap {
        plan.clear_thumbnails = true;
    }
    Some(plan)
}
