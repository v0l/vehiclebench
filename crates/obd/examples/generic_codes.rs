use obd::{dtc_meaning, generic_codes};

fn main() {
    for dtc in generic_codes() {
        println!("{dtc}  {}", dtc_meaning(dtc).text());
    }
}
