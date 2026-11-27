pub const NRC_GENERAL_REJECT: u8 = 0x10;
pub const NRC_SERVICE_NOT_SUPPORTED: u8 = 0x11;
pub const NRC_SUB_FUNCTION_NOT_SUPPORTED: u8 = 0x12;
pub const NRC_INCORRECT_LENGTH: u8 = 0x13;
pub const NRC_BUSY_REPEAT: u8 = 0x21;
pub const NRC_CONDITIONS_NOT_CORRECT: u8 = 0x22;
pub const NRC_SEQUENCE_ERROR: u8 = 0x24;
pub const NRC_OUT_OF_RANGE: u8 = 0x31;
pub const NRC_SECURITY_DENIED: u8 = 0x33;
pub const NRC_INVALID_KEY: u8 = 0x35;
pub const NRC_EXCEEDED_ATTEMPTS: u8 = 0x36;
pub const NRC_TIME_DELAY: u8 = 0x37;
pub const NRC_RESPONSE_PENDING: u8 = 0x78;
pub const NRC_SUB_FUNCTION_NOT_IN_SESSION: u8 = 0x7E;
pub const NRC_SERVICE_NOT_IN_SESSION: u8 = 0x7F;

pub const NRC_NAMES: &[(u8, &str)] = &[
    (0x10, "generalReject"),
    (0x11, "serviceNotSupported"),
    (0x12, "subFunctionNotSupported"),
    (0x13, "incorrectMessageLengthOrInvalidFormat"),
    (0x14, "responseTooLong"),
    (0x21, "busyRepeatRequest"),
    (0x22, "conditionsNotCorrect"),
    (0x24, "requestSequenceError"),
    (0x25, "noResponseFromSubnetComponent"),
    (0x26, "failurePreventsExecutionOfRequestedAction"),
    (0x31, "requestOutOfRange"),
    (0x33, "securityAccessDenied"),
    (0x34, "authenticationRequired"),
    (0x35, "invalidKey"),
    (0x36, "exceedNumberOfAttempts"),
    (0x37, "requiredTimeDelayNotExpired"),
    (0x38, "secureDataTransmissionRequired"),
    (0x39, "secureDataTransmissionNotAllowed"),
    (0x3A, "secureDataVerificationFailed"),
    (0x50, "certificateVerificationFailedInvalidTimePeriod"),
    (0x51, "certificateVerificationFailedInvalidSignature"),
    (0x52, "certificateVerificationFailedInvalidChainOfTrust"),
    (0x53, "certificateVerificationFailedInvalidType"),
    (0x54, "certificateVerificationFailedInvalidFormat"),
    (0x55, "certificateVerificationFailedInvalidContent"),
    (0x56, "certificateVerificationFailedInvalidScope"),
    (0x57, "certificateVerificationFailedInvalidCertificate"),
    (0x58, "ownershipVerificationFailed"),
    (0x59, "challengeCalculationFailed"),
    (0x5A, "settingAccessRightsFailed"),
    (0x5B, "sessionKeyCreationOrDerivationFailed"),
    (0x5C, "configurationDataUsageFailed"),
    (0x5D, "deAuthenticationFailed"),
    (0x70, "uploadDownloadNotAccepted"),
    (0x71, "transferDataSuspended"),
    (0x72, "generalProgrammingFailure"),
    (0x73, "wrongBlockSequenceCounter"),
    (0x78, "requestCorrectlyReceivedResponsePending"),
    (0x7E, "subFunctionNotSupportedInActiveSession"),
    (0x7F, "serviceNotSupportedInActiveSession"),
    (0x81, "rpmTooHigh"),
    (0x82, "rpmTooLow"),
    (0x83, "engineIsRunning"),
    (0x84, "engineIsNotRunning"),
    (0x85, "engineRunTimeTooLow"),
    (0x86, "temperatureTooHigh"),
    (0x87, "temperatureTooLow"),
    (0x88, "vehicleSpeedTooHigh"),
    (0x89, "vehicleSpeedTooLow"),
    (0x8A, "throttleOrPedalTooHigh"),
    (0x8B, "throttleOrPedalTooLow"),
    (0x8C, "transmissionRangeNotInNeutral"),
    (0x8D, "transmissionRangeNotInGear"),
    (0x8F, "brakeSwitchesNotClosed"),
    (0x90, "shifterLeverNotInPark"),
    (0x91, "torqueConverterClutchLocked"),
    (0x92, "voltageTooHigh"),
    (0x93, "voltageTooLow"),
    (0x94, "resourceTemporarilyNotAvailable"),
];

pub fn nrc_name(code: u8) -> &'static str {
    if let Some((_, name)) = NRC_NAMES.iter().find(|(c, _)| *c == code) {
        return name;
    }
    match code {
        0x95..=0xEF => "reservedForSpecificConditionsNotCorrect",
        0xF0..=0xFE => "vehicleManufacturerSpecificConditionsNotCorrect",
        _ => "isoSaeReserved",
    }
}
