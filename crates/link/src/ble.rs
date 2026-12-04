use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use btleplug::api::{
    Central, CharPropFlags, Characteristic, Manager as _, Peripheral as _, ScanFilter, WriteType,
};
use btleplug::platform::{Manager, Peripheral};
use futures::StreamExt;
use tokio::runtime::Runtime;

use crate::LinkError;
use crate::ble_layout::{CharProps, ChosenLayout, GattChar, GattService, choose_layout};
use crate::stream::{ByteStream, Received, StreamLink};

const WRITE_CHUNK: usize = 20;

pub struct BleByteStream {
    runtime: Runtime,
    peripheral: Peripheral,
    write_char: Characteristic,
    write_type: WriteType,
    rx: Receiver<Vec<u8>>,
    leftover: Vec<u8>,
}

pub type BleLink = StreamLink<BleByteStream>;

fn ble_err(e: impl std::fmt::Display) -> LinkError {
    LinkError::Ble(e.to_string())
}

fn props(flags: CharPropFlags) -> CharProps {
    CharProps {
        notify: flags.contains(CharPropFlags::NOTIFY),
        indicate: flags.contains(CharPropFlags::INDICATE),
        write: flags.contains(CharPropFlags::WRITE),
        write_without_response: flags.contains(CharPropFlags::WRITE_WITHOUT_RESPONSE),
    }
}

pub const ADAPTER_ENV: &str = "VEHICLEBENCH_BLE_ADAPTER";

fn select_adapter(infos: &[String], wanted: Option<&str>) -> Result<usize, String> {
    if infos.is_empty() {
        return Err("no Bluetooth adapter found".into());
    }
    let wanted = wanted.map(str::trim).filter(|w| !w.is_empty());
    let Some(wanted) = wanted else {
        return Ok(0);
    };
    let wanted = wanted.to_ascii_lowercase();
    infos
        .iter()
        .position(|i| i.to_ascii_lowercase().contains(&wanted))
        .ok_or_else(|| {
            format!(
                "no Bluetooth adapter matches {wanted:?}; the adapters are [{}]",
                infos.join(", ")
            )
        })
}

fn is_classic_profile_refusal(message: &str) -> bool {
    message.contains("br-connection-profile-unavailable")
}

async fn find_peripheral(target: &str, scan: Duration) -> Result<Peripheral, LinkError> {
    let manager = Manager::new().await.map_err(ble_err)?;
    let mut adapters = manager.adapters().await.map_err(ble_err)?;
    let mut infos = Vec::new();
    for a in &adapters {
        infos.push(a.adapter_info().await.map_err(ble_err)?);
    }
    let wanted = std::env::var(ADAPTER_ENV).ok();
    let index = select_adapter(&infos, wanted.as_deref()).map_err(LinkError::Ble)?;
    let adapter = adapters.swap_remove(index);
    adapter
        .start_scan(ScanFilter::default())
        .await
        .map_err(ble_err)?;
    tokio::time::sleep(scan).await;
    adapter.stop_scan().await.ok();
    let wanted = target.to_ascii_lowercase();
    let mut seen = Vec::new();
    for p in adapter.peripherals().await.map_err(ble_err)? {
        let address = p.address().to_string().to_ascii_lowercase();
        let name = p
            .properties()
            .await
            .ok()
            .flatten()
            .and_then(|pr| pr.local_name)
            .unwrap_or_default();
        if address == wanted || (!name.is_empty() && name.to_ascii_lowercase().contains(&wanted)) {
            return Ok(p);
        }
        seen.push(format!("{address} {name:?}"));
    }
    Err(LinkError::Open {
        target: format!("ble {target}"),
        reason: format!(
            "no device with that address or name after a {} s scan; seen [{}]",
            scan.as_secs(),
            seen.join(", ")
        ),
    })
}

pub fn scan_ble(scan: Duration) -> Result<Vec<crate::BtDevice>, LinkError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(LinkError::Io)?;
    runtime.block_on(async {
        let manager = Manager::new().await.map_err(ble_err)?;
        let adapter = manager
            .adapters()
            .await
            .map_err(ble_err)?
            .into_iter()
            .next()
            .ok_or_else(|| LinkError::Ble("no Bluetooth adapter found".into()))?;
        adapter
            .start_scan(ScanFilter::default())
            .await
            .map_err(ble_err)?;
        tokio::time::sleep(scan).await;
        adapter.stop_scan().await.ok();
        let mut out = Vec::new();
        for p in adapter.peripherals().await.map_err(ble_err)? {
            let name = p
                .properties()
                .await
                .ok()
                .flatten()
                .and_then(|pr| pr.local_name)
                .unwrap_or_default();
            out.push(crate::BtDevice {
                address: p.address().to_string().to_ascii_uppercase(),
                name,
            });
        }
        Ok(out)
    })
}

pub fn open_ble(target: &str, scan: Duration) -> Result<BleLink, LinkError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(LinkError::Io)?;
    let (peripheral, layout, write_char, notify_char) = runtime.block_on(async {
        let p = find_peripheral(target, scan).await?;
        if let Err(e) = p.connect().await {
            let up = p.is_connected().await.unwrap_or(false);
            if !(up && is_classic_profile_refusal(&e.to_string())) {
                return Err(ble_err(e));
            }
        }
        p.discover_services().await.map_err(ble_err)?;
        let services: Vec<GattService> = p
            .services()
            .iter()
            .map(|s| GattService {
                uuid: s.uuid,
                chars: s
                    .characteristics
                    .iter()
                    .map(|c| GattChar {
                        uuid: c.uuid,
                        props: props(c.properties),
                    })
                    .collect(),
            })
            .collect();
        let layout: ChosenLayout = choose_layout(&services).map_err(|reason| LinkError::Open {
            target: format!("ble {target}"),
            reason,
        })?;
        let pick = |uuid| {
            p.characteristics()
                .into_iter()
                .find(|c| c.service_uuid == layout.service && c.uuid == uuid)
                .ok_or_else(|| LinkError::Ble(format!("characteristic {uuid} vanished")))
        };
        let write_char = pick(layout.write)?;
        let notify_char = pick(layout.notify)?;
        p.subscribe(&notify_char).await.map_err(ble_err)?;
        Ok::<_, LinkError>((p, layout, write_char, notify_char))
    })?;
    let (tx, rx) = mpsc::channel();
    let notifications = runtime
        .block_on(peripheral.notifications())
        .map_err(ble_err)?;
    let notify_uuid = notify_char.uuid;
    runtime.spawn(async move {
        let mut stream = notifications;
        while let Some(n) = stream.next().await {
            if n.uuid == notify_uuid && tx.send(n.value).is_err() {
                break;
            }
        }
    });
    let write_type = if layout.write_with_response {
        WriteType::WithResponse
    } else {
        WriteType::WithoutResponse
    };
    let name = format!("BLE {} via {}", peripheral.address(), layout.name);
    Ok(StreamLink::new(
        BleByteStream {
            runtime,
            peripheral,
            write_char,
            write_type,
            rx,
            leftover: Vec::new(),
        },
        name,
    ))
}

impl ByteStream for BleByteStream {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        for chunk in bytes.chunks(WRITE_CHUNK) {
            self.runtime
                .block_on(
                    self.peripheral
                        .write(&self.write_char, chunk, self.write_type),
                )
                .map_err(io::Error::other)?;
        }
        Ok(())
    }

    fn read_within(&mut self, buf: &mut [u8], wait: Duration) -> io::Result<Received> {
        if self.leftover.is_empty() {
            match self.rx.recv_timeout(wait) {
                Ok(chunk) => self.leftover = chunk,
                Err(RecvTimeoutError::Timeout) => return Ok(Received::Nothing),
                Err(RecvTimeoutError::Disconnected) => return Ok(Received::Closed),
            }
        }
        let n = buf.len().min(self.leftover.len());
        buf[..n].copy_from_slice(&self.leftover[..n]);
        self.leftover.drain(..n);
        Ok(Received::Bytes(n))
    }

    fn shutdown(&mut self) -> io::Result<()> {
        self.runtime
            .block_on(self.peripheral.disconnect())
            .map_err(io::Error::other)
    }
}

#[cfg(test)]
mod tests {
    use super::{is_classic_profile_refusal, select_adapter};

    #[test]
    fn the_classic_profile_refusal_of_a_dual_mode_dongle_is_recognised() {
        assert!(is_classic_profile_refusal(
            "org.bluez.Error.Failed: br-connection-profile-unavailable"
        ));
        assert!(!is_classic_profile_refusal("Timeout waiting for reply"));
    }

    fn infos() -> Vec<String> {
        vec![
            "hci0 (usb:v1D6Bp0246d0540)".to_string(),
            "hci1 (usb:v1D6Bp0246d0540)".to_string(),
        ]
    }

    #[test]
    fn no_choice_takes_the_first_adapter() {
        assert_eq!(select_adapter(&infos(), None), Ok(0));
        assert_eq!(select_adapter(&infos(), Some("")), Ok(0));
    }

    #[test]
    fn a_name_picks_that_adapter() {
        assert_eq!(select_adapter(&infos(), Some("hci1")), Ok(1));
        assert_eq!(select_adapter(&infos(), Some("HCI0")), Ok(0));
    }

    #[test]
    fn an_unknown_name_is_refused_and_lists_the_adapters() {
        let e = select_adapter(&infos(), Some("hci7")).unwrap_err();
        assert!(e.contains("hci7"));
        assert!(e.contains("hci0"));
        assert!(e.contains("hci1"));
    }

    #[test]
    fn no_adapters_is_an_error() {
        assert!(select_adapter(&[], None).is_err());
    }
}
