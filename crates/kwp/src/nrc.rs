pub const KWP_NRC_NAMES: &[(u8, &str)] = &[
    (0x10, "generalReject"),
    (0x11, "serviceNotSupported"),
    (0x12, "subFunctionNotSupportedInvalidFormat"),
    (0x21, "busyRepeatRequest"),
    (0x22, "conditionsNotCorrectOrRequestSequenceError"),
    (0x23, "routineNotCompleteOrServiceInProgress"),
    (0x31, "requestOutOfRange"),
    (0x33, "securityAccessDeniedSecurityAccessRequested"),
    (0x35, "invalidKey"),
    (0x36, "exceedNumberOfAttempts"),
    (0x37, "requiredTimeDelayNotExpired"),
    (0x40, "downloadNotAccepted"),
    (0x41, "improperDownloadType"),
    (0x42, "canNotDownloadToSpecifiedAddress"),
    (0x43, "canNotDownloadNumberOfBytesRequested"),
    (0x50, "uploadNotAccepted"),
    (0x51, "improperUploadType"),
    (0x52, "canNotUploadFromSpecifiedAddress"),
    (0x53, "canNotUploadNumberOfBytesRequested"),
    (0x71, "transferSuspended"),
    (0x72, "transferAborted"),
    (0x74, "illegalAddressInBlockTransfer"),
    (0x75, "illegalByteCountInBlockTransfer"),
    (0x76, "illegalBlockTransferType"),
    (0x77, "blockTransferDataChecksumError"),
    (0x78, "requestCorrectlyReceivedResponsePending"),
    (0x79, "incorrectByteCountDuringBlockTransfer"),
    (0x80, "serviceNotSupportedInActiveDiagnosticMode"),
];

pub const KWP_NRC_BUSY: u8 = 0x21;
pub const KWP_NRC_PENDING: u8 = 0x78;

pub fn kwp_nrc_name(code: u8) -> &'static str {
    KWP_NRC_NAMES
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, n)| *n)
        .unwrap_or(match code {
            0x81..=0xFE => "manufacturerSpecific",
            _ => "reserved",
        })
}
