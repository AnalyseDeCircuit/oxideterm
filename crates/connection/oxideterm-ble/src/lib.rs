//! Bluetooth Low Energy discovery and device inspection backed by btleplug.
//!
//! Adapter enumeration, device scanning, and temporary GATT inspection
//! connections are the supported operations here. Callers run these functions
//! on a tokio runtime because btleplug is async end to end.

use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use btleplug::api::{AddressType, Central, Manager as _, Peripheral as _, ScanFilter};
use btleplug::platform::{Manager, PeripheralId};
use thiserror::Error;
use tokio::time::sleep;
use uuid::Uuid;

/// Re-exported so UI layers can store device identity without depending on btleplug.
pub type BlePeripheralId = PeripheralId;

#[cfg(target_os = "linux")]
mod bluez;
#[cfg(target_os = "linux")]
pub use bluez::{BluezDirectedDiscovery, ble_start_directed_discovery};

/// Fixed discovery window; BLE scanning is inherently time-boxed.
pub const BLE_SCAN_DURATION: Duration = Duration::from_secs(5);

/// Poll interval inside [`BleAdapterGuard::scan_for_known_device`]; LE
/// devices commonly advertise every 100 ms to 1 s, so a hit is observed
/// within about one advertising interval.
const TARGETED_SCAN_POLL_INTERVAL: Duration = Duration::from_millis(300);

/// Nordic UART Service (NUS) advertisement UUID; the de facto serial-over-BLE
/// protocol with one writable and one notifiable characteristic.
pub const NORDIC_UART_SERVICE_UUID: Uuid = Uuid::from_u128(0x6e400001_b5a3_f393_e0a9_e50e24dcca9e);

#[derive(Debug, Error)]
pub enum BleError {
    #[error("no bluetooth adapters are available")]
    NoAdapters,
    #[error("connecting to the device timed out")]
    ConnectTimedOut,
    #[error("device is no longer available")]
    DeviceUnavailable,
    #[error("directed discovery failed: {0}")]
    DirectedDiscovery(String),
    #[error("bluetooth operation cancelled")]
    Cancelled,
    #[error(transparent)]
    Platform(#[from] btleplug::Error),
}

#[derive(Clone, Debug)]
pub struct BleAdapterInfo {
    pub name: String,
    /// Manufacturer (or raw USB/PCI id when unknown) resolved from the BlueZ
    /// modalias, so several identical `hciN` entries stay distinguishable.
    /// `None` on platforms whose adapter enumeration carries no modalias.
    pub vendor: Option<String>,
    /// The controller address for this adapter. macOS (CoreBluetooth) does not
    /// expose a controller MAC, so this is `None` there. Used by profiles to
    /// prefer a specific adapter when multiple are present; the caller falls
    /// back to the first adapter when this is absent or unmatched.
    pub adapter_mac: Option<String>,
}

impl BleAdapterInfo {
    /// One-line label for pickers: `hci0 · Cambridge Silicon Radio ·
    /// AA:BB:CC:DD:EE:FF`, omitting the parts a platform does not provide.
    pub fn display_label(&self) -> String {
        let mut label = self.name.clone();
        if let Some(vendor) = &self.vendor {
            label.push_str(" · ");
            label.push_str(vendor);
        }
        if let Some(address) = &self.adapter_mac {
            label.push_str(" · ");
            label.push_str(address);
        }
        label
    }
}

#[derive(Clone, Debug)]
pub struct BleDeviceInfo {
    pub id: BlePeripheralId,
    pub name: Option<String>,
    pub address: String,
    pub rssi: Option<i16>,
    /// True when the advertisement includes NUS, marking devices that speak
    /// the de facto serial-over-BLE protocol.
    pub supports_nus: bool,
    /// Services advertised in the broadcast packets. This is not the full GATT
    /// service table — only UUIDs the device chose to advertise. Use it as an
    /// optimization hint to skip `discover_services` when the profile's target
    /// UUID is already present; fall back to a real discovery otherwise.
    pub advertised_services: Vec<Uuid>,
    /// Whether the device uses a public/static or resolvable/random address.
    /// Profiles store `device_mac` only for public-address devices because
    /// resolvable private addresses rotate every ~15 minutes.
    pub address_type: Option<AddressType>,
}

impl BleDeviceInfo {
    /// Only public, non-placeholder addresses are stable profile identities.
    pub fn persistent_address(&self) -> Option<&str> {
        if !matches!(self.address_type, Some(AddressType::Public)) {
            return None;
        }
        let address = self.address.parse::<btleplug::api::BDAddr>().ok()?;
        (address != btleplug::api::BDAddr::default()).then_some(self.address.as_str())
    }
}

/// Enumerates local central adapters in platform order.
pub async fn ble_list_adapters() -> Result<Vec<BleAdapterInfo>, BleError> {
    let manager = Manager::new().await?;
    let adapters = manager.adapters().await?;
    let mut infos = Vec::with_capacity(adapters.len());
    for adapter in adapters {
        let info = adapter.adapter_info().await?;
        let adapter_mac = adapter.adapter_address().await?.map(|bd| bd.to_string());
        infos.push(BleAdapterInfo {
            name: adapter_display_name(&info).to_string(),
            vendor: adapter_vendor_label(&info),
            adapter_mac,
        });
    }
    Ok(infos)
}

/// Strips the BlueZ modalias suffix btleplug appends to adapter names, e.g.
/// "hci0 (usb:v1D6Bp0246d0555)" becomes "hci0"; the hciN prefix is what users
/// see in bluetoothctl, while the modalias is raw enumeration data. Names
/// without a modalias-typed parenthetical (other platforms) pass through.
fn adapter_display_name(info: &str) -> &str {
    for modalias_prefix in [" (usb:", " (pci:"] {
        if let Some((name, _)) = info.split_once(modalias_prefix) {
            return name;
        }
    }
    info
}

/// Well-known USB vendor ids for Bluetooth radio dongles and built-in
/// modules, kept small on purpose: the goal is distinguishing identical
/// `hciN` entries, not replicating a full usbids database.
const USB_RADIO_VENDORS: &[(u16, &str)] = &[
    (0x0A12, "Cambridge Silicon Radio"),
    (0x0BDA, "Realtek"),
    (0x8087, "Intel"),
    (0x0A5C, "Broadcom"),
    (0x0E8D, "MediaTek"),
    (0x0489, "Foxconn / Hon Hai"),
    (0x04CA, "Lite-On"),
    (0x13D3, "ASMedia"),
    (0x1A86, "WCH (QinHeng)"),
    (0x2C7C, "Quectel"),
    (0x10C4, "Silicon Labs"),
];

/// PCI vendor ids seen on built-in Bluetooth controllers (laptop/mini-PC).
const PCI_RADIO_VENDORS: &[(u16, &str)] = &[
    (0x8086, "Intel"),
    (0x14C3, "MediaTek"),
    (0x14E4, "Broadcom"),
    (0x17CB, "Qualcomm"),
    (0x1022, "AMD"),
    (0x10DE, "NVIDIA"),
];

/// Resolves a BlueZ modalias (`usb:v1D6Bp0246d0555`,
/// `pci:v00008086d00000084sv…`) into a human-facing vendor label. Unknown ids
/// fall back to the raw `usb 1d6b:0246` / `pci 8086` form so adapters stay
/// distinguishable even outside the mapping tables. Returns `None` when the
/// string carries no modalias at all (macOS, Windows).
fn adapter_vendor_label(info: &str) -> Option<String> {
    let modalias = info
        .split_once(" (")
        .map(|(_, rest)| rest.trim_end_matches(')'))?;
    if let Some(usb) = modalias.strip_prefix("usb:") {
        let vid = parse_modalias_field(usb, 'v', 4)?;
        let pid = parse_modalias_field(usb, 'p', 4);
        let vendor = USB_RADIO_VENDORS
            .iter()
            .find(|(id, _)| *id == vid)
            .map(|(_, name)| name.to_string())
            .unwrap_or_else(|| match pid {
                Some(pid) => format!("usb {vid:04x}:{pid:04x}"),
                None => format!("usb {vid:04x}"),
            });
        return Some(vendor);
    }
    if let Some(pci) = modalias.strip_prefix("pci:") {
        let vid = parse_modalias_field(pci, 'v', 8)?;
        let vendor = PCI_RADIO_VENDORS
            .iter()
            .find(|(id, _)| *id == vid)
            .map(|(_, name)| name.to_string())
            .unwrap_or_else(|| format!("pci {vid:04x}"));
        return Some(vendor);
    }
    None
}

/// Reads one hex field (`v1D6B`, `p0246`, `v00008086`) out of a modalias
/// body. Kernel modalias fields have a fixed width (`%04X` for usb, `%08X`
/// for pci), which the parser relies on: the `d` marker that follows the
/// product id is itself a hex digit, so unbounded hex scanning would swallow
/// the next field and overflow. PCI ids pad a 16-bit value to 8 digits, so
/// the value is parsed wide and narrowed.
fn parse_modalias_field(body: &str, marker: char, width: usize) -> Option<u16> {
    let start = body.find(marker)? + marker.len_utf8();
    let hex: String = body[start..].chars().take(width).collect();
    let value = u32::from_str_radix(&hex, 16).ok()?;
    u16::try_from(value).ok()
}

/// Holds a single btleplug [`Adapter`] open across scan, inspection, and
/// connect so peripherals discovered during a scan stay resolvable without
/// re-scanning.
///
/// BlueZ (Linux) reaps unpaired temporary device objects once no discovery
/// session is active, and btleplug caches peripherals per [`Adapter`] on
/// macOS and Windows. Reusing one [`Adapter`] for the whole connection flow
/// avoids both problems: the scan's discovery window stays open (Linux) and
/// its peripheral cache stays populated (macOS/Windows) until the terminal
/// link is up, at which point [`BleAdapterGuard::stop_scan`] releases the
/// radio.
///
/// Every path that drops the guard without calling [`BleAdapterGuard::stop_scan`]
/// first (a failed session runtime, a dropped worker message, an aborted task)
/// releases the discovery window via `Drop`, so the radio never keeps scanning
/// past the guard's lifetime.
pub struct BleAdapterGuard {
    adapter: btleplug::platform::Adapter,
    /// Runtime the guard's btleplug tasks are bound to; `Drop` must schedule
    /// the stop-scan call on it because the underlying OS handles are owned
    /// by that runtime.
    runtime: tokio::runtime::Handle,
    /// True between a successful `start_scan` and the matching stop, so `Drop`
    /// only pays the cleanup cost when a discovery window is actually open.
    scan_active: AtomicBool,
    // A replacement form scan must wait until the previous stop reaches the adapter.
    scan_lease: Option<tokio::sync::OwnedMutexGuard<()>>,
    /// Controller address as reported by the OS, when available. Linux needs
    /// it to name the adapter on the D-Bus for address-based connects; macOS
    /// does not expose a controller address at all.
    adapter_mac: Option<String>,
}

impl BleAdapterGuard {
    /// Opens the adapter whose controller address matches `adapter_mac`, or
    /// the first adapter when the preference is absent or no controller
    /// matches. Matching and opening share one `Manager::adapters()`
    /// enumeration: BlueZ reports adapters in unstable object-tree order, so
    /// a list index resolved in a separate enumeration can select a different
    /// controller. Discovery is not started until [`BleAdapterGuard::scan`]
    /// is called.
    pub async fn open(adapter_mac: Option<&str>) -> Result<Self, BleError> {
        let manager = Manager::new().await.inspect_err(|error| {
            tracing::warn!(error = ?error, "failed to initialize BLE manager");
        })?;
        let adapters = manager.adapters().await.inspect_err(|error| {
            tracing::warn!(error = ?error, "failed to enumerate BLE adapters");
        })?;
        if adapters.is_empty() {
            tracing::warn!("no BLE adapters available");
            return Err(BleError::NoAdapters);
        }
        let mut matched = None;
        if let Some(preferred) = adapter_mac {
            for adapter in &adapters {
                if let Ok(Some(address)) = adapter.adapter_address().await {
                    if address.to_string().eq_ignore_ascii_case(preferred) {
                        matched = Some(adapter.clone());
                        break;
                    }
                }
            }
        }
        let adapter = matched.unwrap_or_else(|| adapters[0].clone());
        // Treated as best-effort: a missing address only disables the
        // address-based direct connect, never the adapter itself.
        let selected_mac = adapter
            .adapter_address()
            .await
            .ok()
            .flatten()
            .map(|address| address.to_string());
        tracing::debug!(
            adapter_count = adapters.len(),
            preferred_mac = adapter_mac.unwrap_or(""),
            selected_mac = selected_mac.as_deref().unwrap_or(""),
            "opened BLE adapter"
        );
        Ok(Self {
            adapter,
            runtime: tokio::runtime::Handle::current(),
            scan_active: AtomicBool::new(false),
            scan_lease: None,
            adapter_mac: selected_mac,
        })
    }

    /// The adapter the guard owns, shared with inspect and connect callers.
    pub fn adapter(&self) -> &btleplug::platform::Adapter {
        &self.adapter
    }

    /// Controller address reported by the OS, when it exposes one.
    pub fn adapter_mac(&self) -> Option<&str> {
        self.adapter_mac.as_deref()
    }

    pub async fn scan_for_form(
        &mut self,
        gate: std::sync::Arc<tokio::sync::Mutex<()>>,
        cancel: &tokio_util::sync::CancellationToken,
    ) -> Result<Vec<BleDeviceInfo>, BleError> {
        self.scan_lease = Some(tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(BleError::Cancelled),
            lease = gate.lock_owned() => lease,
        });
        self.scan_window(BLE_SCAN_DURATION, cancel).await
    }

    /// Runs a discovery window and leaves it running so discovered peripherals
    /// remain addressable while the user selects a device and service.
    pub async fn scan(&self, duration: Duration) -> Result<Vec<BleDeviceInfo>, BleError> {
        self.scan_window(duration, &tokio_util::sync::CancellationToken::new())
            .await
    }

    async fn scan_window(
        &self,
        duration: Duration,
        cancel: &tokio_util::sync::CancellationToken,
    ) -> Result<Vec<BleDeviceInfo>, BleError> {
        let adapter_mac = self.adapter_mac.as_deref().unwrap_or("");
        let duration_ms = duration.as_millis() as u64;
        if let Err(error) = self.adapter.start_scan(ScanFilter::default()).await {
            tracing::warn!(
                adapter_mac,
                duration_ms,
                error = ?error,
                "failed to start BLE scan"
            );
            return Err(error.into());
        }
        self.scan_active
            .store(true, std::sync::atomic::Ordering::Release);
        // Pair a successful start with a stop even if cancellation raced the
        // platform's start callback. Never abandon the callback half-way.
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(BleError::Cancelled),
            result = async {
                sleep(duration).await;
                self.discovered_devices().await
            } => result,
        };
        let devices = match result {
            Ok(devices) => devices,
            Err(error) => {
                self.stop_scan().await;
                return Err(error);
            }
        };
        tracing::debug!(
            adapter_mac,
            duration_ms,
            discovered_devices = devices.len(),
            "BLE scan completed"
        );
        // Discovery stays open: the guard owns it and closes it with
        // [`BleAdapterGuard::stop_scan`] once the terminal link is up, or
        // through `Drop` if the guard is discarded without that call.
        Ok(devices)
    }

    /// Reads the peripherals the guard's open discovery window has already
    /// collected, without starting a new scan. Callers that received the guard
    /// from an earlier scan (e.g. the connection form) must use this instead
    /// of [`BleAdapterGuard::scan`]: BlueZ rejects a second `start_scan` while
    /// one is active, and restarting discovery would also let BlueZ reap the
    /// temporary device objects the caller's selection refers to.
    pub async fn discovered_devices(&self) -> Result<Vec<BleDeviceInfo>, BleError> {
        let peripherals = self.adapter.peripherals().await?;
        let mut devices = collect_discovered_devices(peripherals).await;
        devices.sort_by(device_sort_order);
        Ok(devices)
    }

    /// Runs a discovery window narrowed to one known identity and returns the
    /// peripheral as soon as it appears. Windows and macOS can only address
    /// devices their stacks currently know (WinRT resolves a stored MAC,
    /// CoreBluetooth retrieves a stored identifier) and that knowledge is
    /// cold after a reboot or an adapter restart; this window makes the
    /// advertising device reappear in the adapter's peripheral list. Neither
    /// platform exposes an address filter at the API level, so the radio
    /// scans broadly while the match stays exact and the window ends on the
    /// first hit. Like [`BleAdapterGuard::scan`] the window is left open for
    /// the caller's connect; a miss or an enumeration error stops it here.
    pub async fn scan_for_known_device(
        &self,
        identity: &BleKnownIdentity,
        timeout: Duration,
    ) -> Result<Option<btleplug::platform::Peripheral>, BleError> {
        self.adapter.start_scan(ScanFilter::default()).await?;
        self.scan_active
            .store(true, std::sync::atomic::Ordering::Release);
        let deadline = Instant::now() + timeout;
        loop {
            let peripherals = match self.adapter.peripherals().await {
                Ok(peripherals) => peripherals,
                Err(error) => {
                    self.stop_scan().await;
                    return Err(error.into());
                }
            };
            for peripheral in peripherals {
                if peripheral_matches_identity(&peripheral, identity).await {
                    // The window stays open: the caller connects through this
                    // handle and closes it once the link has settled.
                    return Ok(Some(peripheral));
                }
            }
            if Instant::now() >= deadline {
                self.stop_scan().await;
                return Ok(None);
            }
            sleep(TARGETED_SCAN_POLL_INTERVAL).await;
        }
    }

    /// Stops the discovery window the guard started. Safe to call when no
    /// scan is running.
    pub async fn stop_scan(&self) {
        // Keep the guard armed if the future is dropped or the adapter rejects the stop.
        if self.scan_active.load(std::sync::atomic::Ordering::Acquire)
            && matches!(
                tokio::time::timeout(Duration::from_secs(2), self.adapter.stop_scan()).await,
                Ok(Ok(()))
            )
        {
            self.scan_active
                .store(false, std::sync::atomic::Ordering::Release);
        }
    }
}

impl Drop for BleAdapterGuard {
    fn drop(&mut self) {
        // A discarded guard must not leave the discovery window open on the
        // radio. The stop call is async, so it is scheduled on the runtime the
        // adapter was created on (btleplug's OS handles live there); when that
        // runtime is already gone the process is shutting down anyway and the
        // OS reclaims the radio, so the failed spawn is swallowed.
        if !self
            .scan_active
            .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            return;
        }
        let adapter = self.adapter.clone();
        let lease = self.scan_lease.take();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.runtime.spawn(async move {
                let _lease = lease;
                let _ = tokio::time::timeout(Duration::from_secs(2), adapter.stop_scan()).await;
            });
        }));
    }
}

/// Reads properties from discovered peripherals into the UI-facing record
/// format, skipping devices whose properties are no longer readable.
async fn collect_discovered_devices(
    peripherals: Vec<btleplug::platform::Peripheral>,
) -> Vec<BleDeviceInfo> {
    let mut devices = Vec::with_capacity(peripherals.len());
    for peripheral in peripherals {
        // Read properties while discovery is still running: BlueZ removes
        // unpaired temporary devices around stop_scan, and querying such a
        // removed /org/bluez/.../dev_XX path fails with a Properties
        // UnknownMethod error that would otherwise abort the whole scan.
        // A device vanishing mid-enumeration is skipped instead of failing
        // the scan because it is no longer addressable anyway.
        // Anonymous peripherals still carry an address, so they stay listed
        // with a name fallback instead of being dropped.
        if let Some(info) = ble_peripheral_info(&peripheral).await {
            devices.push(info);
        }
    }
    devices
}

/// Reads one peripheral's cached properties into a device info without
/// requiring a discovery window. Returns `None` when the platform cannot
/// report properties for the handle (e.g. a BlueZ device object that vanished
/// mid-enumeration).
pub async fn ble_peripheral_info(
    peripheral: &btleplug::platform::Peripheral,
) -> Option<BleDeviceInfo> {
    let properties = peripheral.properties().await.ok()??;
    Some(BleDeviceInfo {
        id: peripheral.id(),
        name: properties.local_name,
        address: properties.address.to_string(),
        rssi: properties.rssi,
        supports_nus: advertises_nus(&properties.services),
        advertised_services: properties.services.clone(),
        address_type: properties.address_type,
    })
}

/// Identity a platform can address without a discovery window, built from
/// profile clues.
///
/// The macOS CoreBluetooth identifier is platform-local: a profile synced
/// from macOS carries an identifier no other platform can resolve, so
/// non-Apple builds only consider the public MAC (and vice versa — CoreBluetooth
/// cannot connect by MAC at all).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BleKnownIdentity {
    /// Public/static MAC. Linux matches the BlueZ device list; Windows opens
    /// an address-based peripheral handle.
    Mac(String),
    /// macOS CoreBluetooth peripheral identifier (a platform UUID string).
    #[cfg(target_vendor = "apple")]
    MacosIdentifier(String),
}

impl BleKnownIdentity {
    /// Picks the best direct-connect identity from saved profile clues.
    /// Returns `None` when no clue is usable on this platform, so the caller
    /// falls back to the scan flow (typically a cross-platform synced profile
    /// matched by name): CoreBluetooth cannot address a peripheral by MAC, so
    /// Apple builds only accept the platform identifier, while other
    /// platforms cannot resolve a foreign macOS identifier and only accept
    /// the public MAC.
    pub fn from_clues(device_mac: Option<&str>, platform_identifier: Option<&str>) -> Option<Self> {
        #[cfg(target_vendor = "apple")]
        {
            // CoreBluetooth cannot address a peripheral by MAC, so the
            // stored address never drives a direct connect here.
            let _ = device_mac;
            let identifier = platform_identifier?.trim();
            identifier.parse::<Uuid>().ok()?;
            Some(Self::MacosIdentifier(identifier.to_string()))
        }
        #[cfg(not(target_vendor = "apple"))]
        {
            let _ = platform_identifier;
            // Re-validate like the persisted-clue contract: only a parseable
            // non-placeholder address may drive a direct connect.
            let mac = device_mac?.trim().to_owned();
            let address = mac.parse::<btleplug::api::BDAddr>().ok()?;
            (address != btleplug::api::BDAddr::default()).then_some(Self::Mac(mac))
        }
    }

    /// Address or identifier string used as the last-resort device label and
    /// address when the platform cannot report properties for the handle.
    pub fn clue_label(&self) -> &str {
        match self {
            Self::Mac(mac) => mac,
            #[cfg(target_vendor = "apple")]
            Self::MacosIdentifier(identifier) => identifier,
        }
    }
}

/// Exact match for [`BleAdapterGuard::scan_for_known_device`]: the stored
/// MAC where the platform reports addresses, and on macOS the stored
/// CoreBluetooth identifier. Names are not unique device identities.
async fn peripheral_matches_identity(
    peripheral: &btleplug::platform::Peripheral,
    identity: &BleKnownIdentity,
) -> bool {
    match identity {
        BleKnownIdentity::Mac(mac) => ble_peripheral_info(peripheral)
            .await
            .is_some_and(|info| info.address.eq_ignore_ascii_case(mac)),
        #[cfg(target_vendor = "apple")]
        BleKnownIdentity::MacosIdentifier(identifier) => {
            peripheral.id().to_string().eq_ignore_ascii_case(identifier)
        }
    }
}

/// Resolves `identity` against platform caches without starting a discovery
/// window: BlueZ keeps known devices across sessions, Windows can open a
/// peripheral straight from a Bluetooth address, and CoreBluetooth retrieves
/// known peripherals by identifier. Returns `None` when the platform cannot
/// currently address the device; callers fall back to a scan window and any
/// real platform error surfaces there.
pub async fn ble_resolve_known_device(
    adapter: &btleplug::platform::Adapter,
    identity: &BleKnownIdentity,
) -> Option<btleplug::platform::Peripheral> {
    #[cfg(target_os = "linux")]
    {
        let BleKnownIdentity::Mac(mac) = identity;
        let peripherals = adapter.peripherals().await.ok()?;
        for peripheral in peripherals {
            if let Some(info) = ble_peripheral_info(&peripheral).await {
                if info.address.eq_ignore_ascii_case(mac) {
                    return Some(peripheral);
                }
            }
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        let BleKnownIdentity::Mac(mac) = identity;
        // Creates a peripheral straight from the address so bonded or
        // OS-cached devices are reachable without waiting for an
        // advertisement; a device Windows does not know fails later at
        // connect time.
        let address = mac.parse::<btleplug::api::BDAddr>().ok()?;
        adapter
            .add_peripheral(&btleplug::platform::PeripheralId::from(address))
            .await
            .ok()
    }
    #[cfg(target_vendor = "apple")]
    {
        // Apple builds still carry the Mac variant (the enum is shared), but
        // CoreBluetooth cannot address by MAC and from_clues never produces
        // one here, so anything else is a caller bug: resolve to None.
        let BleKnownIdentity::MacosIdentifier(identifier) = identity else {
            return None;
        };
        let id = btleplug::platform::PeripheralId::from(identifier.parse::<Uuid>().ok()?);
        let mut retrieved = adapter
            .retrieve_peripherals(btleplug::api::RetrievePeripheralsOptions {
                identifiers: Some(vec![id]),
                services: None,
            })
            .await
            .ok()?;
        retrieved.pop()
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_vendor = "apple")))]
    {
        let _ = (adapter, identity);
        None
    }
}

/// Orders NUS-capable devices first, then named devices, then by address so
/// the most useful selections surface at the top of the list.
fn device_sort_order(a: &BleDeviceInfo, b: &BleDeviceInfo) -> std::cmp::Ordering {
    b.supports_nus
        .cmp(&a.supports_nus)
        .then_with(|| a.name.is_none().cmp(&b.name.is_none()))
        .then_with(|| a.name.cmp(&b.name))
        .then_with(|| a.address.cmp(&b.address))
}

/// Matches the Nordic UART Service UUID against the advertised service list.
fn advertises_nus(services: &[Uuid]) -> bool {
    services.contains(&NORDIC_UART_SERVICE_UUID)
}

/// Upper bound for the inspection link; BlueZ has no connect timeout contract,
/// so an absent device must not park the inspection task indefinitely.
const BLE_INSPECT_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// GATT layout snapshot of one device, taken over a temporary inspection
/// connection that is closed again before returning.
#[derive(Clone, Debug)]
pub struct BleDeviceDetails {
    pub name: Option<String>,
    pub address: String,
    /// True when the link predated the inspection, so the caller knows the
    /// device was already connected elsewhere and was not disconnected here.
    pub was_connected: bool,
    pub services: Vec<BleServiceInfo>,
}

#[derive(Clone, Debug)]
pub struct BleServiceInfo {
    pub uuid: Uuid,
    pub primary: bool,
    pub characteristics: Vec<BleCharacteristicInfo>,
}

#[derive(Clone, Debug)]
pub struct BleCharacteristicInfo {
    pub uuid: Uuid,
    /// Canonical ATT property names in spec order, e.g. `read`, `notify`;
    /// protocol terms kept untranslated like the dBm unit.
    pub properties: Vec<&'static str>,
}

/// How long a reopened discovery window is given to make bluetoothd recreate
/// a reaped device object before the lookup is reported as failed.
const BLE_REDISCOVER_TIMEOUT: Duration = Duration::from_secs(3);
/// Poll interval while waiting for the recreated object to appear.
const BLE_REDISCOVER_POLL: Duration = Duration::from_millis(250);

/// Builds a link to a device that an earlier scan listed, reopening discovery
/// first when the adapter no longer has a usable handle to it.
///
/// On Linux the BlueZ device object may have been reaped, and on macOS or
/// Windows the peripheral may be absent from this adapter's cache. Reopening
/// discovery makes the device available again. The discovery window's
/// lifetime is owned by the caller's [`BleAdapterGuard`], so this function
/// does not stop it; closing the window too early would reap the object again
/// before the link is up.
///
/// The second value reports whether the link predated this call, letting the
/// caller leave a connection owned elsewhere untouched.
pub async fn ble_connect_discovered_device(
    adapter: &btleplug::platform::Adapter,
    id: &BlePeripheralId,
    connect_timeout: Duration,
    cancelled: &tokio_util::sync::CancellationToken,
) -> Result<(btleplug::platform::Peripheral, bool), BleError> {
    match adapter.peripheral(id).await {
        Ok(peripheral) => {
            let was_connected = peripheral.is_connected().await?;
            connect_if_needed(&peripheral, was_connected, connect_timeout, cancelled).await?;
            Ok((peripheral, was_connected))
        }
        Err(_) => {
            adapter.start_scan(ScanFilter::default()).await?;
            // The discovery window only needs to stay open until the device
            // object is recreated and the link is up; every exit path below
            // must close it again, otherwise a discovery session leaks for
            // the whole connection lifetime (and blocks other consumers'
            // filters on this adapter).
            let result = tokio::select! {
                biased;
                _ = cancelled.cancelled() => Err(BleError::Cancelled),
                result = wait_for_recreated_peripheral(adapter, id) => match result {
                    Some(peripheral) => {
                        connect_if_needed(&peripheral, false, connect_timeout, cancelled)
                            .await
                            .map(|()| (peripheral, false))
                    }
                    None => Err(BleError::DeviceUnavailable),
                },
            };
            let _ = adapter.stop_scan().await;
            result
        }
    }
}

/// Connects only when the link does not already exist; a connection owned by
/// another consumer survives instead of being replaced. A failed or timed-out
/// connect still best-effort releases the link: cancelling the connect future
/// does not guarantee the platform stack aborts the in-flight link request,
/// so a background-completed connection would otherwise leak with no owner.
async fn connect_if_needed(
    peripheral: &btleplug::platform::Peripheral,
    was_connected: bool,
    connect_timeout: Duration,
    cancelled: &tokio_util::sync::CancellationToken,
) -> Result<(), BleError> {
    if was_connected {
        return Ok(());
    }
    let result = tokio::select! {
        biased;
        _ = cancelled.cancelled() => Err(BleError::Cancelled),
        result = tokio::time::timeout(connect_timeout, peripheral.connect()) => match result {
            Ok(result) => result.map_err(BleError::from),
            Err(_) => Err(BleError::ConnectTimedOut),
        },
    };
    let peripheral_id = peripheral.id();
    let connect_timeout_ms = connect_timeout.as_millis() as u64;
    match &result {
        Ok(()) => tracing::info!(peripheral_id = ?peripheral_id, "connected to BLE peripheral"),
        Err(error) => {
            tracing::warn!(
                peripheral_id = ?peripheral_id,
                connect_timeout_ms,
                error = ?error,
                "failed to connect to BLE peripheral"
            );
            // Cancellation must undo a platform connect that may finish after its future is dropped.
            let _ = tokio::time::timeout(Duration::from_secs(2), peripheral.disconnect()).await;
        }
    }
    result
}

/// Connects to one discovered device just long enough to read its GATT
/// layout, then disconnects unless the link already existed.
///
/// `adapter` must be the same one used by the scan that listed `id`; reusing
/// it keeps the BlueZ object (Linux) or the peripheral cache (macOS/Windows)
/// alive without re-scanning.
pub async fn ble_inspect_device(
    adapter: &btleplug::platform::Adapter,
    id: BlePeripheralId,
    cancel: &tokio_util::sync::CancellationToken,
) -> Result<BleDeviceDetails, BleError> {
    let (peripheral, was_connected) =
        ble_connect_discovered_device(adapter, &id, BLE_INSPECT_CONNECT_TIMEOUT, cancel).await?;
    let inspect_result = tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(BleError::Cancelled),
        result = tokio::time::timeout(BLE_INSPECT_CONNECT_TIMEOUT, inspect_connected(&peripheral, was_connected)) =>
            result.unwrap_or(Err(BleError::Platform(btleplug::Error::TimedOut(BLE_INSPECT_CONNECT_TIMEOUT)))),
    };
    // The inspection link is temporary; a link this call did not create belongs
    // to another consumer and must survive the inspection.
    if !was_connected {
        let _ = tokio::time::timeout(Duration::from_secs(2), peripheral.disconnect()).await;
    }
    inspect_result
}

/// Waits for bluetoothd to recreate a device object that was reaped when the
/// scanning window closed.
async fn wait_for_recreated_peripheral(
    adapter: &btleplug::platform::Adapter,
    id: &BlePeripheralId,
) -> Option<btleplug::platform::Peripheral> {
    let deadline = Instant::now() + BLE_REDISCOVER_TIMEOUT;
    loop {
        sleep(BLE_REDISCOVER_POLL).await;
        if let Ok(peripheral) = adapter.peripheral(id).await {
            return Some(peripheral);
        }
        if Instant::now() >= deadline {
            return None;
        }
    }
}

/// Reads the GATT layout over a link the caller already established.
async fn inspect_connected(
    peripheral: &btleplug::platform::Peripheral,
    was_connected: bool,
) -> Result<BleDeviceDetails, BleError> {
    peripheral.discover_services().await?;
    let properties = peripheral
        .properties()
        .await?
        .ok_or(BleError::DeviceUnavailable)?;
    let services = peripheral
        .services()
        .iter()
        .map(|service| BleServiceInfo {
            uuid: service.uuid,
            primary: service.primary,
            characteristics: service
                .characteristics
                .iter()
                .map(|characteristic| BleCharacteristicInfo {
                    uuid: characteristic.uuid,
                    properties: characteristic_property_names(characteristic.properties),
                })
                .collect(),
        })
        .collect();
    Ok(BleDeviceDetails {
        name: properties.local_name,
        address: properties.address.to_string(),
        was_connected,
        services,
    })
}

/// Maps ATT characteristic property bits to canonical spec names in spec
/// declaration order.
fn characteristic_property_names(flags: btleplug::api::CharPropFlags) -> Vec<&'static str> {
    use btleplug::api::CharPropFlags as Flags;
    let mut names = Vec::new();
    if flags.contains(Flags::BROADCAST) {
        names.push("broadcast");
    }
    if flags.contains(Flags::READ) {
        names.push("read");
    }
    if flags.contains(Flags::WRITE_WITHOUT_RESPONSE) {
        names.push("write-without-response");
    }
    if flags.contains(Flags::WRITE) {
        names.push("write");
    }
    if flags.contains(Flags::NOTIFY) {
        names.push("notify");
    }
    if flags.contains(Flags::INDICATE) {
        names.push("indicate");
    }
    if flags.contains(Flags::AUTHENTICATED_SIGNED_WRITES) {
        names.push("authenticated-signed-writes");
    }
    if flags.contains(Flags::EXTENDED_PROPERTIES) {
        names.push("extended-properties");
    }
    names
}

/// Returns a human-readable short name for Bluetooth SIG 16-bit service UUIDs;
/// non-16-bit UUIDs (including vendor services like NUS) fall back to their
/// full canonical form.
pub fn service_short_name(uuid: &Uuid) -> String {
    let Some(value) = extract_16bit_uuid(uuid) else {
        return uuid.to_string();
    };
    let name = match value {
        0x1800 => "Generic Access",
        0x1801 => "Generic Attribute",
        0x1802 => "Immediate Alert",
        0x1803 => "Link Loss",
        0x1804 => "Tx Power",
        0x1805 => "Current Time",
        0x1806 => "Reference Time Update",
        0x1807 => "Next DST Change",
        0x1808 => "Glucose",
        0x1809 => "Health Thermometer",
        0x180A => "Device Information",
        0x180D => "Heart Rate",
        0x180E => "Phone Alert Status",
        0x180F => "Battery Service",
        0x1810 => "Blood Pressure",
        0x1811 => "Alert Notification",
        0x1812 => "HID",
        0x1813 => "Scan Parameters",
        0x1814 => "Running Speed and Cadence",
        0x1815 => "Automation IO",
        0x1816 => "Cycling Speed and Cadence",
        0x1818 => "Cycling Power",
        0x1819 => "Location and Navigation",
        0x181A => "Environmental Sensing",
        0x181B => "Body Composition",
        0x181C => "User Data",
        0x181D => "Weight Scale",
        0x181E => "Bond Management",
        0x181F => "Continuous Glucose Monitoring",
        0x1820 => "Internet Protocol Support",
        0x1821 => "Indoor Positioning",
        0x1822 => "Pulse Oximeter",
        0x1823 => "HTTP Proxy",
        0x1824 => "Transport Discovery",
        0x1825 => "Object Transfer",
        0x1826 => "Fitness Machine",
        0x1827 => "Mesh Provisioning",
        0x1828 => "Mesh Proxy",
        0x1829 => "Reconnection Configuration",
        0x182A => "Insulin Delivery",
        0x182B => "Binary Sensor",
        0x182C => "Emergency Configuration",
        0x182D => "Physical Activity Monitor",
        0x182E => "Elapsed Time",
        0x182F => "Generic Health Sensor",
        0x1830 => "Audio Input Control",
        0x1831 => "Volume Control",
        0x1832 => "Audio Stream Control",
        0x1833 => "Bearing Information",
        0x1834 => "Constant Tone Extension",
        0x1835 => "Telephone Bearer",
        0x1836 => "Generic Telephone Bearer",
        0x1837 => "Microphone Control",
        0x1838 => "Audio Stream Content Control",
        0x1843 => "Coordinated Set Identification",
        0x1844 => "Device Time",
        0x1845 => "Constant Tone Extension Sync",
        0x1848 => "Published Audio Capabilities",
        0x1849 => "Basic Audio Announcement",
        0x184A => "Broadcast Audio Announcement",
        0x184B => "Common Audio",
        0x184C => "Hearing Access",
        0x184D => "Telephony and Media Audio",
        0x184E => "Public Broadcast Announcement",
        0x184F => "Electronic Shelf Label",
        0x1850 => "Gaming Audio",
        0x1851 => "Mesh Proxy Solicitation",
        _ => return format!("0x{value:04X}"),
    };
    name.to_string()
}

/// User-facing label for a GATT service. The Nordic UART Service is the de
/// facto serial-over-BLE protocol this terminal targets, so it shows the
/// well-known acronym instead of its 128-bit vendor UUID; SIG 16-bit UUIDs
/// use their assigned name and everything else falls back to the full
/// canonical UUID. Shared by the discovery table and the terminal info bar.
pub fn service_display_name(uuid: &Uuid) -> String {
    if *uuid == NORDIC_UART_SERVICE_UUID {
        return "NUS".to_string();
    }
    service_short_name(uuid)
}

/// Display label for a stored service UUID string. Profiles keep the UUID as
/// a string, so a value that fails to parse falls back to the raw text rather
/// than hiding the identifier.
pub fn service_display_name_from_str(raw: &str) -> String {
    Uuid::parse_str(raw)
        .map(|uuid| service_display_name(&uuid))
        .unwrap_or_else(|_| raw.to_string())
}

/// A 16-bit Bluetooth UUID is the 32-bit identifier `0x0000XXXX` embedded in
/// the Bluetooth base UUID `00000000-0000-1000-8000-00805F9B34FB`.
fn extract_16bit_uuid(uuid: &Uuid) -> Option<u16> {
    let bytes = uuid.as_bytes();
    let mut base = [
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0x80, 0x5F, 0x9B, 0x34,
        0xFB,
    ];
    base[2] = bytes[2];
    base[3] = bytes[3];
    if bytes == &base {
        Some(u16::from_be_bytes([bytes[2], bytes[3]]))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BleAdapterInfo, BleKnownIdentity, NORDIC_UART_SERVICE_UUID, adapter_display_name,
        adapter_vendor_label, advertises_nus, characteristic_property_names,
    };
    use btleplug::api::CharPropFlags;
    use uuid::Uuid;

    #[cfg(not(target_vendor = "apple"))]
    #[test]
    fn known_identity_from_clues_prefers_a_valid_public_mac() {
        let mac = Some("AA:BB:CC:DD:EE:FF");
        assert_eq!(
            BleKnownIdentity::from_clues(mac, None),
            Some(BleKnownIdentity::Mac("AA:BB:CC:DD:EE:FF".to_string()))
        );
        // Lowercase input stays verbatim so matching keeps its own
        // case-insensitive comparison downstream.
        assert_eq!(
            BleKnownIdentity::from_clues(Some("aa:bb:cc:dd:ee:ff"), None),
            Some(BleKnownIdentity::Mac("aa:bb:cc:dd:ee:ff".to_string()))
        );
    }

    #[test]
    fn known_identity_from_clues_rejects_unusable_addresses_and_empty_clues() {
        // The all-zero placeholder is what CoreBluetooth reports when no real
        // MAC exists; it must never drive a direct connect.
        assert_eq!(
            BleKnownIdentity::from_clues(Some("00:00:00:00:00:00"), None),
            None
        );
        assert_eq!(
            BleKnownIdentity::from_clues(Some("not-an-address"), None),
            None
        );
        assert_eq!(BleKnownIdentity::from_clues(None, None), None);
    }

    #[cfg(target_vendor = "apple")]
    #[test]
    fn known_identity_from_clues_prefers_the_platform_identifier_on_apple() {
        let identifier = "1b4d2f6e-1234-4c5d-9e8f-aabbccddeeff";
        assert_eq!(
            BleKnownIdentity::from_clues(Some("AA:BB:CC:DD:EE:FF"), Some(identifier)),
            Some(BleKnownIdentity::MacosIdentifier(identifier.to_string()))
        );
        // CoreBluetooth cannot address a peripheral by MAC, so MAC-only
        // clues (e.g. a Linux-saved profile synced over) must fall back to
        // the scan flow instead of attempting a direct connect.
        assert_eq!(
            BleKnownIdentity::from_clues(Some("AA:BB:CC:DD:EE:FF"), None),
            None
        );
        assert_eq!(
            BleKnownIdentity::from_clues(Some("AA:BB:CC:DD:EE:FF"), Some("nope")),
            None
        );
        assert_eq!(
            BleKnownIdentity::from_clues(None, Some(identifier)),
            Some(BleKnownIdentity::MacosIdentifier(identifier.to_string()))
        );
    }

    #[cfg(not(target_vendor = "apple"))]
    #[test]
    fn known_identity_from_clues_ignores_foreign_identifiers_off_apple() {
        // A macOS CoreBluetooth identifier synced into a profile cannot be
        // resolved on this platform; only the MAC may drive a direct connect.
        assert_eq!(
            BleKnownIdentity::from_clues(
                Some("AA:BB:CC:DD:EE:FF"),
                Some("1b4d2f6e-1234-4c5d-9e8f-aabbccddeeff")
            ),
            Some(BleKnownIdentity::Mac("AA:BB:CC:DD:EE:FF".to_string()))
        );
        assert_eq!(
            BleKnownIdentity::from_clues(None, Some("1b4d2f6e-1234-4c5d-9e8f-aabbccddeeff")),
            None
        );
    }

    #[test]
    fn adapter_display_name_strips_modalias_but_keeps_other_parentheticals() {
        assert_eq!(adapter_display_name("hci0 (usb:v1D6Bp0246d0555)"), "hci0");
        assert_eq!(
            adapter_display_name("hci0 (pci:v00008086d00000084sv00008086sd0010bcE0sc01sc01)"),
            "hci0"
        );
        assert_eq!(adapter_display_name("hci1"), "hci1");
        // Names without a modalias-typed parenthetical must survive untouched,
        // so the strip stays limited to the BlueZ enumeration format.
        assert_eq!(
            adapter_display_name("Generic Adapter (internal)"),
            "Generic Adapter (internal)"
        );
    }

    #[test]
    fn adapter_vendor_label_maps_known_usb_and_pci_vendors() {
        assert_eq!(
            adapter_vendor_label("hci0 (usb:v0A12p0001d8891)"),
            Some("Cambridge Silicon Radio".to_string())
        );
        assert_eq!(
            adapter_vendor_label("hci0 (usb:v1D6Bp0246d0555)"),
            Some("usb 1d6b:0246".to_string())
        );
        assert_eq!(
            adapter_vendor_label("hci0 (pci:v00008086d00000084sv00008086sd0010bcE0sc01sc01)"),
            Some("Intel".to_string())
        );
        assert_eq!(
            adapter_vendor_label("hci0 (pci:v00001234d00005678sv00001234sd5678bcE0sc01sc01)"),
            Some("pci 1234".to_string())
        );
        // macOS and Windows adapter names carry no modalias at all.
        assert_eq!(adapter_vendor_label("hci0"), None);
        assert_eq!(
            adapter_vendor_label("Generic Adapter (internal)"),
            None,
            "non-modalias parentheticals must not be parsed as vendor data"
        );
    }

    #[test]
    fn advertises_nus_matches_only_the_nordic_uart_service_uuid() {
        // The canonical string form pins the constant against u128 typos.
        let nus = Uuid::parse_str("6e400001-b5a3-f393-e0a9-e50e24dcca9e").unwrap();
        assert_eq!(nus, NORDIC_UART_SERVICE_UUID);
        assert!(advertises_nus(&[nus]));
        assert!(!advertises_nus(&[]));
        assert!(!advertises_nus(&[Uuid::from_u128(
            0x6e400002_b5a3_f393_e0a9_e50e24dcca9e
        )]));
    }

    #[test]
    fn characteristic_property_names_follow_spec_order() {
        // write-without-response must stay ahead of write so the rendered
        // property list is stable and matches the ATT declaration order.
        let combined = CharPropFlags::WRITE | CharPropFlags::WRITE_WITHOUT_RESPONSE;
        assert_eq!(
            characteristic_property_names(combined),
            vec!["write-without-response", "write"]
        );
        assert_eq!(
            characteristic_property_names(CharPropFlags::READ | CharPropFlags::NOTIFY),
            vec!["read", "notify"]
        );
        assert!(characteristic_property_names(CharPropFlags::empty()).is_empty());
    }

    #[test]
    fn service_names_resolve_nus_sig_16bit_and_vendor_uuids() {
        let battery = Uuid::parse_str("0000180f-0000-1000-8000-00805f9b34fb").unwrap();
        let unknown_sig = Uuid::parse_str("0000fb00-0000-1000-8000-00805f9b34fb").unwrap();
        let vendor = Uuid::from_u128(0x0000fd5d_b5a3_f393_e0a9_e50e24dcca9e);

        assert_eq!(super::service_short_name(&battery), "Battery Service");
        assert_eq!(super::service_short_name(&unknown_sig), "0xFB00");
        assert_eq!(
            super::service_short_name(&NORDIC_UART_SERVICE_UUID),
            "6e400001-b5a3-f393-e0a9-e50e24dcca9e"
        );

        assert_eq!(
            super::service_display_name(&NORDIC_UART_SERVICE_UUID),
            "NUS"
        );
        assert_eq!(super::service_display_name(&battery), "Battery Service");
        assert_eq!(
            super::service_display_name(&vendor),
            "0000fd5d-b5a3-f393-e0a9-e50e24dcca9e"
        );
    }
}
