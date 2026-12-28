// Read only part of the Razer feature report protocol, enough for the battery of a mouse

const VENDOR: &str = "vid_1532";
// DeathAdder V4 Pro on its cable and on its receiver
const PRODUCTS: [&str; 2] = ["pid_00be", "pid_00bf"];
const INTERFACE: &str = "mi_00";
const TRANSACTION: u8 = 0x1f;
const COMMAND_CLASS: u8 = 0x07;
const SUCCESS: u8 = 0x02;

// The report id, always zero, and the 90 bytes behind it
pub const REPORT_LEN: usize = 91;
pub type Report = [u8; REPORT_LEN];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Query {
    Level = 0x80,
    Charging = 0x84,
}

pub fn is_mouse(device_path: &str) -> bool {
    let path = device_path.to_lowercase();
    path.contains(VENDOR) && path.contains(INTERFACE) && PRODUCTS.iter().any(|p| path.contains(p))
}

fn checksum(report: &Report) -> u8 {
    report[3..89].iter().fold(0, |sum, byte| sum ^ byte)
}

pub fn request(query: Query) -> Report {
    let mut report = [0; REPORT_LEN];
    report[2] = TRANSACTION;
    report[6] = 2;
    report[7] = COMMAND_CLASS;
    report[8] = query as u8;
    report[89] = checksum(&report);
    report
}

// None while the mouse sleeps or is busy, or when the answer belongs to another program
pub fn answer(query: Query, report: &Report) -> Option<u8> {
    let valid = report[1] == SUCCESS
        && report[7] == COMMAND_CLASS
        && report[8] == query as u8
        && report[89] == checksum(report);
    valid.then_some(report[10])
}

pub fn percent(raw: u8) -> u8 {
    ((u16::from(raw) * 100 + 127) / 255) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(query: Query, value: u8) -> Report {
        let mut report = request(query);
        report[1] = SUCCESS;
        report[10] = value;
        report[89] = checksum(&report);
        report
    }

    #[test]
    fn asks_for_the_battery() {
        let report = request(Query::Level);
        assert_eq!(report[..9], [0, 0, 0x1f, 0, 0, 0, 2, 7, 0x80]);
        assert_eq!(report[89], 2 ^ 7 ^ 0x80);
    }

    #[test]
    fn reads_only_matching_answers() {
        let good = reply(Query::Level, 217);
        assert_eq!(answer(Query::Level, &good), Some(217));
        assert_eq!(answer(Query::Charging, &good), None);
        let mut asleep = good;
        asleep[1] = 4;
        assert_eq!(answer(Query::Level, &asleep), None);
        let mut broken = good;
        broken[10] = 3;
        assert_eq!(answer(Query::Level, &broken), None);
    }

    #[test]
    fn percent_covers_the_range() {
        assert_eq!([0, 128, 217, 255].map(percent), [0, 50, 85, 100]);
    }

    #[test]
    fn finds_the_control_interface() {
        assert!(is_mouse(
            r"\\?\HID#VID_1532&PID_00BF&MI_00#a&18aeee7&0&0000#{x}"
        ));
        assert!(!is_mouse(
            r"\\?\HID#VID_1532&PID_00BF&MI_01&Col02#a&1&0&0001#{x}"
        ));
        assert!(!is_mouse(r"\\?\HID#VID_046D&PID_00BF&MI_00#a&1&0&0000#{x}"));
    }
}
