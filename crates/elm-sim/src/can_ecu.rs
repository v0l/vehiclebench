use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use isotp::{CanBus, CanChannel, IsoTpConfig, Transport, TransportError};

use crate::server::SharedCar;
use crate::uds_ecu::UdsEcu;

pub struct CanEcuHandle {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<(), TransportError>>>,
}

impl CanEcuHandle {
    pub fn stop(mut self) -> Result<(), TransportError> {
        self.stop.store(true, Ordering::SeqCst);
        match self.thread.take().map(JoinHandle::join) {
            Some(Ok(r)) => r,
            Some(Err(_)) => Err(TransportError::Bus(
                "the simulated ECU thread panicked".into(),
            )),
            None => Ok(()),
        }
    }
}

impl Drop for CanEcuHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub fn ecu_config(tester: &IsoTpConfig) -> IsoTpConfig {
    tester.reversed()
}

fn answer(car: &SharedCar, request: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut car = car.lock().unwrap_or_else(|e| e.into_inner());
    let service = *request.first()?;
    if let Some(uds) = car.uds.as_mut()
        && UdsEcu::handles(service)
    {
        return uds.handle(request, Instant::now());
    }
    car.answer(request)
}

pub fn serve_can<B: CanBus + 'static>(bus: B, config: IsoTpConfig, car: SharedCar) -> CanEcuHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let thread = thread::Builder::new()
        .name("can-ecu".into())
        .spawn(move || {
            let (bs, st) = {
                let c = car.lock().unwrap_or_else(|e| e.into_inner());
                c.uds
                    .as_ref()
                    .map(|u| (u.block_size, u.st_min))
                    .unwrap_or((0, 0))
            };
            let mut config = config;
            config.block_size = bs;
            config.st_min = st;
            let mut ch = CanChannel::new(bus, config);
            while !flag.load(Ordering::SeqCst) {
                let got = match ch.recv(Duration::from_millis(20)) {
                    Ok(Some(g)) => g,
                    Ok(None) => continue,
                    Err(e) if e.is_timeout() => continue,
                    Err(TransportError::WrongSequence { .. }) => continue,
                    Err(e) => return Err(e),
                };
                let Some(messages) = answer(&car, &got.payload) else {
                    continue;
                };
                let delay = {
                    let c = car.lock().unwrap_or_else(|e| e.into_inner());
                    c.uds
                        .as_ref()
                        .map(|u| u.pending_interval)
                        .unwrap_or(Duration::ZERO)
                };
                for m in messages {
                    let is_pending = m.len() == 3 && m[0] == 0x7F && m[2] == 0x78;
                    match ch.send(&m) {
                        Ok(()) => {}
                        Err(e) if e.is_timeout() => break,
                        Err(e) => return Err(e),
                    }
                    if is_pending && !delay.is_zero() {
                        thread::sleep(delay);
                    }
                }
            }
            Ok(())
        })
        .expect("spawn the simulated CAN ECU");
    CanEcuHandle {
        stop,
        thread: Some(thread),
    }
}
