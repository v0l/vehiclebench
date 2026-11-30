mod common;

use can_net_sim::flash::{ROUTINE_CHECK, ROUTINE_ERASE, crc32, sealed, stock_image};
use can_net_sim::net::NodeId;
use can_net_sim::shipped::shipped;
use can_net_sim::wire::MS;
use can_net_sim::{Network, parse};
use common::{ask, heard_timeout, network};

const START: u32 = 0x80000;

fn flash_net() -> (Network, NodeId) {
    network(shipped("flash").unwrap().text)
}

fn unlock(net: &mut Network, t: NodeId) {
    assert_eq!(ask(net, t, "engine", &[0x10, 0x02])[..2], [0x50, 0x02]);
    let seed = ask(net, t, "engine", &[0x27, 0x11]);
    assert_eq!(&seed[..2], &[0x67, 0x11]);
    let s = u32::from_be_bytes([seed[2], seed[3], seed[4], seed[5]]);
    let key = s.wrapping_add(0x1357_9BDF).to_be_bytes();
    assert_eq!(
        ask(
            net,
            t,
            "engine",
            &[0x27, 0x12, key[0], key[1], key[2], key[3]]
        ),
        vec![0x67, 0x12]
    );
}

fn addr(a: u32) -> [u8; 4] {
    a.to_be_bytes()
}

fn erase(net: &mut Network, t: NodeId, at: u32, size: u16) -> Vec<u8> {
    let a = addr(at);
    let s = size.to_be_bytes();
    let r = ROUTINE_ERASE.to_be_bytes();
    final_answer(
        net,
        t,
        &[
            0x31, 0x01, r[0], r[1], 0x24, a[0], a[1], a[2], a[3], s[0], s[1],
        ],
    )
}

fn final_answer(net: &mut Network, t: NodeId, payload: &[u8]) -> Vec<u8> {
    let before = net.tester(t).messages().len();
    net.physical(t, "engine", payload);
    let end = net.now() + 6000 * MS;
    net.sim.run_while(end, |s| {
        s.node::<can_net_sim::tester::Tester>(t)
            .unwrap()
            .messages()
            .iter()
            .skip(before)
            .all(|m| m.2.len() == 3 && m.2[2] == 0x78)
    });
    net.tester(t)
        .messages()
        .into_iter()
        .skip(before)
        .map(|m| m.2)
        .find(|p| !(p.len() == 3 && p[2] == 0x78))
        .expect("a final answer")
}

#[test]
fn the_flash_network_validates_and_its_stock_image_carries_its_checksum() {
    let file = parse(shipped("flash").unwrap().text).unwrap();
    let cfg = file.module("engine").unwrap().flash.clone().unwrap();
    let image = stock_image(&cfg);
    assert_eq!(image.len(), 4096);
    assert_eq!(&image[..10], b"SIMFLASH01");
    assert!(sealed(&image));
    let end = image.len() - 4;
    assert_eq!(image[end..], crc32(&image[..end]).to_be_bytes());
}

#[test]
fn memory_services_are_refused_outside_the_bootloader_and_before_the_key() {
    let (mut net, t) = flash_net();
    let read = [0x23, 0x24, 0x00, 0x08, 0x00, 0x00, 0x00, 0x10];
    assert_eq!(ask(&mut net, t, "engine", &read), vec![0x7F, 0x23, 0x7F]);
    ask(&mut net, t, "engine", &[0x10, 0x02]);
    assert_eq!(ask(&mut net, t, "engine", &read), vec![0x7F, 0x23, 0x33]);
    assert_eq!(
        ask(&mut net, t, "engine", &[0x27, 0x12, 0, 0, 0, 0]),
        vec![0x7F, 0x27, 0x24]
    );
    ask(&mut net, t, "engine", &[0x27, 0x11]);
    assert_eq!(
        ask(&mut net, t, "engine", &[0x27, 0x12, 1, 2, 3, 4]),
        vec![0x7F, 0x27, 0x35]
    );
}

#[test]
fn read_memory_answers_the_stock_bytes_once_unlocked() {
    let (mut net, t) = flash_net();
    unlock(&mut net, t);
    let a = addr(START);
    let got = ask(
        &mut net,
        t,
        "engine",
        &[0x23, 0x24, a[0], a[1], a[2], a[3], 0x00, 0x10],
    );
    let stock = net.flash("engine").unwrap().memory.clone();
    assert_eq!(got[0], 0x63);
    assert_eq!(&got[1..], &stock[..16]);
    let past = addr(START + 4090);
    assert_eq!(
        ask(
            &mut net,
            t,
            "engine",
            &[0x23, 0x24, past[0], past[1], past[2], past[3], 0x00, 0x10]
        ),
        vec![0x7F, 0x23, 0x31]
    );
}

#[test]
fn an_upload_streams_the_whole_flash_in_blocks() {
    let (mut net, t) = flash_net();
    unlock(&mut net, t);
    let a = addr(START);
    assert_eq!(
        ask(
            &mut net,
            t,
            "engine",
            &[0x35, 0x00, 0x24, a[0], a[1], a[2], a[3], 0x10, 0x00]
        ),
        vec![0x75, 0x20, 0x01, 0x02]
    );
    let mut image = Vec::new();
    let mut seq = 1u8;
    while image.len() < 4096 {
        let r = ask(&mut net, t, "engine", &[0x36, seq]);
        assert_eq!(&r[..2], &[0x76, seq]);
        image.extend_from_slice(&r[2..]);
        seq = seq.wrapping_add(1);
    }
    assert_eq!(ask(&mut net, t, "engine", &[0x37]), vec![0x77]);
    assert_eq!(image, net.flash("engine").unwrap().memory);
}

#[test]
fn erase_download_and_check_write_a_sealed_image() {
    let (mut net, t) = flash_net();
    unlock(&mut net, t);
    let mut new = net.flash("engine").unwrap().memory.clone();
    new[0x100] ^= 0x55;
    can_net_sim::flash::seal(&mut new);
    let a = addr(START);
    assert_eq!(
        ask(
            &mut net,
            t,
            "engine",
            &[0x34, 0x00, 0x24, a[0], a[1], a[2], a[3], 0x10, 0x00]
        ),
        vec![0x7F, 0x34, 0x70]
    );
    let r = ROUTINE_ERASE.to_be_bytes();
    assert_eq!(
        final_answer(
            &mut net,
            t,
            &[
                0x31, 0x01, r[0], r[1], 0x24, a[0], a[1], a[2], a[3], 0x10, 0x00
            ]
        ),
        vec![0x71, 0x01, 0xFF, 0x00, 0x00]
    );
    assert!(!net.flash("engine").unwrap().valid);
    assert_eq!(
        ask(
            &mut net,
            t,
            "engine",
            &[0x34, 0x00, 0x24, a[0], a[1], a[2], a[3], 0x10, 0x00]
        ),
        vec![0x74, 0x20, 0x01, 0x02]
    );
    for (i, chunk) in new.chunks(256).enumerate() {
        let seq = (i + 1) as u8;
        let mut req = vec![0x36, seq];
        req.extend_from_slice(chunk);
        assert_eq!(ask(&mut net, t, "engine", &req), vec![0x76, seq]);
    }
    assert_eq!(ask(&mut net, t, "engine", &[0x37]), vec![0x77]);
    let c = ROUTINE_CHECK.to_be_bytes();
    assert_eq!(
        ask(&mut net, t, "engine", &[0x31, 0x01, c[0], c[1]]),
        vec![0x71, 0x01, 0x02, 0x02, 0x00]
    );
    let f = net.flash("engine").unwrap();
    assert!(f.valid);
    assert_eq!(f.memory, new);
}

#[test]
fn a_check_after_a_bad_image_reports_the_checksum_wrong() {
    let (mut net, t) = flash_net();
    unlock(&mut net, t);
    let mut new = net.flash("engine").unwrap().memory.clone();
    new[0x100] ^= 0x55;
    let ans = erase(&mut net, t, START, 0x1000);
    assert_eq!(ans, vec![0x71, 0x01, 0xFF, 0x00, 0x00]);
    let a = addr(START);
    ask(
        &mut net,
        t,
        "engine",
        &[0x34, 0x00, 0x24, a[0], a[1], a[2], a[3], 0x10, 0x00],
    );
    for (i, chunk) in new.chunks(256).enumerate() {
        let mut req = vec![0x36, (i + 1) as u8];
        req.extend_from_slice(chunk);
        ask(&mut net, t, "engine", &req);
    }
    ask(&mut net, t, "engine", &[0x37]);
    let c = ROUTINE_CHECK.to_be_bytes();
    assert_eq!(
        ask(&mut net, t, "engine", &[0x31, 0x01, c[0], c[1]]),
        vec![0x71, 0x01, 0x02, 0x02, 0x01]
    );
    assert!(!net.flash("engine").unwrap().valid);
}

#[test]
fn an_invalid_application_stops_answering_obd_but_the_bootloader_still_talks() {
    let (mut net, t) = flash_net();
    unlock(&mut net, t);
    erase(&mut net, t, START, 0x1000);
    net.run_for(100 * MS);
    ask(&mut net, t, "engine", &[0x10, 0x01]);
    let before = net.tester(t).messages().len();
    net.physical(t, "engine", &[0x01, 0x0C]);
    net.run_for(300 * MS);
    assert_eq!(net.tester(t).messages().len(), before);
    assert_eq!(ask(&mut net, t, "engine", &[0x10, 0x02])[..2], [0x50, 0x02]);
}

#[test]
fn a_power_loss_mid_download_leaves_a_half_written_invalid_flash_and_the_module_comes_back() {
    let (mut net, t) = flash_net();
    net.flash_mut("engine")
        .unwrap()
        .faults_mut()
        .power_loss_block = Some(3);
    unlock(&mut net, t);
    erase(&mut net, t, START, 0x1000);
    net.run_for(100 * MS);
    let a = addr(START);
    ask(
        &mut net,
        t,
        "engine",
        &[0x34, 0x00, 0x24, a[0], a[1], a[2], a[3], 0x10, 0x00],
    );
    let data = vec![0x42u8; 256];
    for seq in 1..=2u8 {
        let mut req = vec![0x36, seq];
        req.extend_from_slice(&data);
        assert_eq!(ask(&mut net, t, "engine", &req), vec![0x76, seq]);
    }
    let mut req = vec![0x36, 3];
    req.extend_from_slice(&data);
    let before = net.tester(t).messages().len();
    net.physical(t, "engine", &req);
    net.run_for(200 * MS);
    assert_eq!(net.tester(t).messages().len(), before);
    assert!(heard_timeout(net.tester(t)));
    let m = net.module("engine").unwrap();
    assert!(!m.online);
    assert_eq!(m.power_cuts.len(), 1);
    net.run_for(600 * MS);
    let m = net.module("engine").unwrap();
    assert!(m.online);
    let f = m.ecu.flash.as_ref().unwrap();
    assert!(!f.valid);
    assert!(!f.unlocked);
    assert_eq!(&f.memory[512..640], &[0x42u8; 128][..]);
    assert!(f.memory[640..768].iter().all(|b| *b == 0xFF));
    assert_eq!(m.ecu.session, 1);
}

#[test]
fn a_dropped_block_gets_no_answer_and_its_repeat_is_accepted_once() {
    let (mut net, t) = flash_net();
    net.flash_mut("engine").unwrap().faults_mut().drop_block = Some(2);
    unlock(&mut net, t);
    erase(&mut net, t, START, 0x1000);
    net.run_for(100 * MS);
    let a = addr(START);
    ask(
        &mut net,
        t,
        "engine",
        &[0x34, 0x00, 0x24, a[0], a[1], a[2], a[3], 0x10, 0x00],
    );
    let mut req = vec![0x36, 1];
    req.extend_from_slice(&[1u8; 256]);
    assert_eq!(ask(&mut net, t, "engine", &req), vec![0x76, 1]);
    let mut two = vec![0x36, 2];
    two.extend_from_slice(&[2u8; 256]);
    let before = net.tester(t).messages().len();
    net.physical(t, "engine", &two);
    net.run_for(200 * MS);
    assert_eq!(net.tester(t).messages().len(), before);
    assert_eq!(ask(&mut net, t, "engine", &two), vec![0x76, 2]);
    assert_eq!(ask(&mut net, t, "engine", &two), vec![0x76, 2]);
    let f = net.flash("engine").unwrap();
    assert_eq!(f.written_blocks, 2);
    assert_eq!(&f.memory[256..512], &[2u8; 256][..]);
}

#[test]
fn a_refused_routine_answers_conditions_not_correct() {
    let (mut net, t) = flash_net();
    net.flash_mut("engine").unwrap().faults_mut().refuse_routine = Some(ROUTINE_ERASE);
    unlock(&mut net, t);
    assert_eq!(erase(&mut net, t, START, 0x1000), vec![0x7F, 0x31, 0x22]);
    assert!(net.flash("engine").unwrap().valid);
}

#[test]
fn flash_settings_are_checked_with_line_numbers() {
    let text = shipped("flash")
        .unwrap()
        .text
        .replace("session = 2\nerase_pending", "session = 1\nerase_pending")
        .replace("algorithm = \"add\"", "algorithm = \"maker\"");
    let errors = parse(&text).unwrap_err();
    let all: Vec<String> = errors.iter().map(|e| e.to_string()).collect();
    assert!(
        all.iter()
            .any(|e| e.contains("flash session 1 must be listed in sessions and not the default")),
        "{all:?}"
    );
    assert!(
        all.iter()
            .any(|e| e.contains("\"maker\" is not one of the simulator algorithms")),
        "{all:?}"
    );
    assert!(errors.iter().all(|e| e.line.is_some()), "{all:?}");
}
