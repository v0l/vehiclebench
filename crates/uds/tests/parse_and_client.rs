use std::collections::VecDeque;
use std::time::{Duration, Instant};

use isotp::{CanId, Received, Transport, TransportError};
use uds::*;

#[derive(Debug)]
struct Case {
    name: String,
    request: Vec<u8>,
    answers: Vec<Vec<u8>>,
}

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect()
}

fn cases() -> Vec<Case> {
    include_str!("fixtures/uds_answers.txt")
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let (name, rest) = l.split_once(':').unwrap();
            let (req, ans) = rest.split_once("=>").unwrap();
            Case {
                name: name.trim().into(),
                request: hex(req),
                answers: ans.split('|').map(hex).collect(),
            }
        })
        .collect()
}

fn case(name: &str) -> Case {
    cases()
        .into_iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("no fixture {name}"))
}

type Timed = Vec<(Duration, Vec<u8>)>;

struct Scripted {
    expect: VecDeque<(Vec<u8>, Timed)>,
    queue: VecDeque<(Instant, Vec<u8>)>,
    sent: Vec<Vec<u8>>,
}

const ECU: CanId = CanId::standard(0x7E0);

impl Scripted {
    fn new() -> Self {
        Scripted {
            expect: VecDeque::new(),
            queue: VecDeque::new(),
            sent: Vec::new(),
        }
    }

    fn on(mut self, c: &Case) -> Self {
        self.expect.push_back((
            c.request.clone(),
            c.answers
                .iter()
                .map(|a| (Duration::ZERO, a.clone()))
                .collect(),
        ));
        self
    }

    fn on_timed(mut self, req: &[u8], answers: Timed) -> Self {
        self.expect.push_back((req.to_vec(), answers));
        self
    }
}

impl Transport for Scripted {
    fn send(&mut self, payload: &[u8]) -> Result<(), TransportError> {
        self.sent.push(payload.to_vec());
        let (want, answers) = self.expect.pop_front().expect("an expected request");
        assert_eq!(payload, want.as_slice());
        let mut at = Instant::now();
        for (delay, a) in answers {
            at += delay;
            self.queue.push_back((at, a));
        }
        Ok(())
    }

    fn send_functional(&mut self, payload: &[u8]) -> Result<(), TransportError> {
        self.sent.push(payload.to_vec());
        Ok(())
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<Received>, TransportError> {
        let Some((at, _)) = self.queue.front() else {
            std::thread::sleep(timeout);
            return Ok(None);
        };
        let now = Instant::now();
        if *at > now + timeout {
            std::thread::sleep(timeout);
            return Ok(None);
        }
        std::thread::sleep(at.saturating_duration_since(now));
        let (_, payload) = self.queue.pop_front().unwrap();
        Ok(Some(Received {
            from: CanId::standard(0x7E8),
            payload,
        }))
    }

    fn target(&self) -> CanId {
        ECU
    }

    fn describe(&self) -> String {
        "scripted".into()
    }
}

fn client(s: Scripted) -> UdsClient<Scripted> {
    UdsClient::with_timing(
        s,
        Timing {
            p2: Duration::from_millis(100),
            p2_star: Duration::from_millis(300),
            max_pending: Duration::from_secs(2),
        },
    )
}

#[test]
fn every_fixture_line_parses() {
    assert_eq!(cases().len(), 14);
}

#[test]
fn session_control_reads_p2_and_p2_star() {
    let mut c = client(Scripted::new().on(&case("session_extended")));
    let t = c.session_control(0x03).unwrap();
    assert_eq!(
        t,
        SessionTiming {
            session: 3,
            p2_ms: 50,
            p2_star_ms: 5000
        }
    );
    assert_eq!(c.timing().p2_star, Duration::from_millis(5000));
}

#[test]
fn session_control_without_timing_bytes() {
    let mut c = client(Scripted::new().on(&case("session_default_short")));
    assert_eq!(c.session_control(0x01).unwrap().session, 1);
}

#[test]
fn tester_present() {
    let mut c = client(Scripted::new().on(&case("tester_present")));
    c.tester_present().unwrap();
}

#[test]
fn read_vin_by_identifier() {
    let mut c = client(Scripted::new().on(&case("read_vin")));
    let v = c.read_did(DID_VIN).unwrap();
    assert_eq!(v, b"1D4GP00R55B123456");
    assert_eq!(
        format_value(DID_VIN, &v),
        "\"1D4GP00R55B123456\" (31 44 34 47 50 30 30 52 35 35 42 31 32 33 34 35 36)"
    );
}

#[test]
fn read_two_identifiers_in_one_request() {
    let mut c = client(Scripted::new().on(&case("read_two_dids")));
    let v = c
        .read_dids(&[DID_SPARE_PART_NUMBER, DID_SUPPLIER_SOFTWARE_VERSION])
        .unwrap();
    assert_eq!(v[0], (0xF187, b"SIM-PART-0001".to_vec()));
    assert_eq!(v[1], (0xF195, b"0.1.0".to_vec()));
}

#[test]
fn response_pending_then_the_answer() {
    let mut c = client(Scripted::new().on(&case("read_serial_pending")));
    assert_eq!(c.read_did(DID_ECU_SERIAL_NUMBER).unwrap(), b"SIM0000000042");
    assert_eq!(c.pending_seen(), 1);
    assert_eq!(c.log()[0].responses.len(), 2);
}

#[test]
fn response_pending_extends_the_wait_past_p2() {
    let answers = vec![
        (Duration::from_millis(20), hex("7F 22 78")),
        (Duration::from_millis(250), hex("7F 22 78")),
        (Duration::from_millis(250), hex("62 F1 8C 41")),
    ];
    let mut c = client(Scripted::new().on_timed(&[0x22, 0xF1, 0x8C], answers));
    let start = Instant::now();
    assert_eq!(c.read_did(0xF18C).unwrap(), b"A");
    assert!(start.elapsed() >= Duration::from_millis(500));
    assert_eq!(c.pending_seen(), 2);
}

#[test]
fn response_pending_that_never_ends() {
    let answers = vec![(Duration::from_millis(10), hex("7F 22 78"))];
    let mut c = client(Scripted::new().on_timed(&[0x22, 0xF1, 0x8C], answers));
    let err = c.read_did(0xF18C).unwrap_err();
    assert!(
        matches!(err, UdsError::PendingTooLong { service: 0x22, .. }),
        "{err}"
    );
}

#[test]
fn pending_wait_is_capped_by_max_pending() {
    let answers: Vec<(Duration, Vec<u8>)> = (0..40)
        .map(|_| (Duration::from_millis(100), hex("7F 22 78")))
        .collect();
    let mut c = client(Scripted::new().on_timed(&[0x22, 0xF1, 0x8C], answers));
    let start = Instant::now();
    let err = c.read_did(0xF18C).unwrap_err();
    assert!(matches!(err, UdsError::PendingTooLong { .. }), "{err}");
    assert!(start.elapsed() < Duration::from_millis(2500));
}

#[test]
fn no_answer_within_p2() {
    let mut c = client(Scripted::new().on_timed(&[0x3E, 0x00], vec![]));
    let err = c.tester_present().unwrap_err();
    assert!(
        matches!(err, UdsError::NoResponse { service: 0x3E, .. }),
        "{err}"
    );
    assert!(err.to_string().contains("within 1"), "{err}");
}

#[test]
fn unknown_identifier_is_a_named_negative_response() {
    let mut c = client(Scripted::new().on(&case("read_unknown_did")));
    let err = c.read_did(0x1234).unwrap_err();
    assert_eq!(err.nrc(), Some(0x31));
    assert_eq!(
        err.to_string(),
        "7E8 refused service 22: NRC 31 requestOutOfRange"
    );
}

#[test]
fn dtc_count_by_status_mask() {
    let mut c = client(Scripted::new().on(&case("dtc_count")));
    let n = c.dtc_count(0xFF).unwrap();
    assert_eq!(n.count, 6);
    assert_eq!(dtc_format_name(n.format), "ISO 14229-1");
}

#[test]
fn dtcs_by_status_mask_with_status_bits() {
    let mut c = client(Scripted::new().on(&case("dtc_by_mask")));
    let list = c.dtcs_by_status(0x08).unwrap();
    let shown: Vec<String> = list
        .records
        .iter()
        .map(|r| format!("{} {}", r.dtc, r.status))
        .collect();
    assert_eq!(
        shown,
        vec![
            "P0133-00 09 (testFailed, confirmedDTC)",
            "P0420-00 08 (confirmedDTC)",
            "P0300-00 2F (testFailed, testFailedThisOperationCycle, pendingDTC, confirmedDTC, testFailedSinceLastClear)",
            "B1000-2F 08 (confirmedDTC)",
            "U3000-08 08 (confirmedDTC)",
        ]
    );
}

#[test]
fn supported_dtcs_include_a_network_code() {
    let mut c = client(Scripted::new().on(&case("dtc_supported")));
    let list = c.supported_dtcs().unwrap();
    assert_eq!(list.records.len(), 6);
    assert_eq!(list.records[3].dtc.to_string(), "U0100-87");
    assert!(
        list.records[3]
            .status
            .names()
            .contains(&"testNotCompletedSinceLastClear")
    );
}

#[test]
fn snapshot_record_by_dtc() {
    let mut c = client(Scripted::new().on(&case("dtc_snapshot")));
    let r = c.snapshot(UdsDtc(0x030000), 0x01).unwrap();
    assert_eq!(r.dtc.code().to_string(), "P0300");
    assert_eq!(r.records, vec![(0x01, hex("01 01 F4 0C 1A F8"))]);
}

#[test]
fn extended_data_after_two_pending_answers() {
    let mut c = client(Scripted::new().on(&case("dtc_extended")));
    let r = c.extended_data(UdsDtc(0x030000), 0xFF).unwrap();
    assert_eq!(c.pending_seen(), 2);
    assert_eq!(r.records, vec![(0x01, hex("05 02 10 00"))]);
}

#[test]
fn extended_data_with_known_record_length_splits_records() {
    let r = parse_record_data(&hex("03 00 00 2F 01 05 02 10"), Some(1)).unwrap();
    assert_eq!(r.records, vec![(0x01, vec![0x05]), (0x02, vec![0x10])]);
    assert!(parse_record_data(&hex("03 00 00 2F 01 05 02"), Some(1)).is_err());
}

#[test]
fn plain_requests_refuse_every_write_service_and_send_nothing() {
    let mut s = Scripted::new();
    s.expect.clear();
    let mut c = client(s);
    for req in [
        vec![0x14, 0xFF, 0xFF, 0xFF],
        vec![0x2E, 0xF1, 0x99, 0x00],
        vec![0x31, 0x01, 0x02, 0x03],
        vec![0x2F, 0x01, 0x00, 0x03],
    ] {
        let err = c.request(&req).unwrap_err();
        assert!(matches!(err, UdsError::WriteNotAllowed { .. }), "{err}");
        assert!(err.to_string().contains("write gate"), "{err}");
    }
    assert!(c.transport().sent.is_empty());
    assert!(c.log().is_empty());
}

#[test]
fn a_write_request_reports_the_ecu_refusal() {
    let mut c = client(Scripted::new().on(&case("clear_refused")));
    let err = c.request_write(&[0x14, 0xFF, 0xFF, 0xFF]).unwrap_err();
    assert_eq!(err.nrc(), Some(0x22));
    assert!(err.to_string().contains("conditionsNotCorrect"));
}

#[test]
fn a_write_request_with_a_positive_answer() {
    let mut c = client(Scripted::new().on_timed(
        &[0x14, 0xFF, 0xFF, 0xFF],
        vec![(Duration::ZERO, vec![0x54])],
    ));
    assert!(
        c.request_write(&[0x14, 0xFF, 0xFF, 0xFF])
            .unwrap()
            .is_empty()
    );
}

struct NotShipped;

impl KeyAlgorithm for NotShipped {
    fn name(&self) -> &str {
        "none"
    }
    fn key(&self, _level: u8, _seed: &[u8]) -> Result<Vec<u8>, String> {
        Err("no algorithm is shipped".into())
    }
}

struct Inverted;

impl KeyAlgorithm for Inverted {
    fn name(&self) -> &str {
        "simulator test algorithm"
    }
    fn key(&self, _level: u8, seed: &[u8]) -> Result<Vec<u8>, String> {
        Ok(seed.iter().map(|b| !b).collect())
    }
}

#[test]
fn security_access_in_the_wrong_session() {
    let mut c = client(Scripted::new().on(&case("security_wrong_session")));
    let err = c.security_access(0x01, &Inverted).unwrap_err();
    assert!(
        err.to_string()
            .contains("serviceNotSupportedInActiveSession"),
        "{err}"
    );
}

#[test]
fn security_access_uses_the_plugged_algorithm() {
    let mut c = client(
        Scripted::new()
            .on_timed(
                &[0x27, 0x01],
                vec![(Duration::ZERO, hex("67 01 12 34 56 78"))],
            )
            .on_timed(
                &[0x27, 0x02, 0xED, 0xCB, 0xA9, 0x87],
                vec![(Duration::ZERO, hex("67 02"))],
            ),
    );
    assert_eq!(
        c.security_access(0x01, &Inverted).unwrap(),
        SecurityOutcome::Unlocked
    );
}

#[test]
fn security_access_zero_seed_means_unlocked() {
    let mut c = client(Scripted::new().on_timed(
        &[0x27, 0x01],
        vec![(Duration::ZERO, hex("67 01 00 00 00 00"))],
    ));
    assert_eq!(
        c.security_access(0x01, &NotShipped).unwrap(),
        SecurityOutcome::AlreadyUnlocked
    );
}

#[test]
fn security_access_without_an_algorithm_says_so() {
    let mut c = client(Scripted::new().on_timed(
        &[0x27, 0x01],
        vec![(Duration::ZERO, hex("67 01 12 34 56 78"))],
    ));
    let err = c.security_access(0x01, &NotShipped).unwrap_err();
    assert!(err.to_string().contains("no algorithm is shipped"), "{err}");
    assert!(c.request_seed(0x02).is_err());
}

#[test]
fn wrong_reply_is_reported() {
    let mut c =
        client(Scripted::new().on_timed(&[0x3E, 0x00], vec![(Duration::ZERO, hex("62 F1 90"))]));
    assert!(matches!(
        c.tester_present().unwrap_err(),
        UdsError::WrongReply { .. }
    ));
}

#[test]
fn malformed_lists_are_errors() {
    assert!(parse_dtc_list(&hex("FF 01 33 00")).is_err());
    assert!(parse_count(&hex("FF 01 00")).is_err());
    assert!(parse_did_values(&[0xF190], &hex("F1 91 00")).is_err());
    assert!(parse_session(&[]).is_err());
}

#[test]
fn nrc_names_cover_the_table_and_ranges() {
    assert_eq!(nrc_name(0x78), "requestCorrectlyReceivedResponsePending");
    assert_eq!(nrc_name(0x7F), "serviceNotSupportedInActiveSession");
    assert_eq!(nrc_name(0x93), "voltageTooLow");
    assert_eq!(nrc_name(0xA0), "reservedForSpecificConditionsNotCorrect");
    assert_eq!(
        nrc_name(0xF5),
        "vehicleManufacturerSpecificConditionsNotCorrect"
    );
    assert_eq!(nrc_name(0x00), "isoSaeReserved");
    assert_eq!(describe_nrc(0x22), "22 conditionsNotCorrect");
}

#[test]
fn did_names_and_ranges() {
    assert_eq!(did_name(0xF190), Some("VIN"));
    assert_eq!(did_name(0xF18C), Some("ECUSerialNumber"));
    assert_eq!(did_name(0x1234), None);
    assert_eq!(did_range(0x1234), "vehicle manufacturer specific");
    assert_eq!(did_range(0xF190), "standardised identification");
    assert_eq!(parse_did("F190"), Some(0xF190));
    assert_eq!(parse_did("0xf187"), Some(0xF187));
    assert_eq!(parse_did("F1900"), None);
    assert_eq!(format_value(DID_ACTIVE_SESSION, &[3]), "03 (extended)");
}

#[test]
fn standard_did_table_matches_the_shipped_csv() {
    let csv = include_str!("../../../data/samples/standard_uds_dids.csv");
    let rows: Vec<(u16, &str)> = csv
        .lines()
        .skip(1)
        .map(|l| {
            let mut f = l.split(',');
            (
                u16::from_str_radix(f.next().unwrap(), 16).unwrap(),
                f.next().unwrap(),
            )
        })
        .collect();
    assert_eq!(rows, STANDARD_DIDS.to_vec());
}
