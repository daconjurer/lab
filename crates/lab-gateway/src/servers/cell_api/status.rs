//! The errors of the cell API: the one place that turns a failure into a gRPC status and the reason a client branches on.

use lab_capabilities::CapabilityError;
use lab_quantities::InvalidQuantity;
use tonic::{Code, Status};
use tonic_types::{ErrorDetails, StatusExt};

use crate::cell::call::CallError;

/// The domain of every reason, which says whose reasons they are.
const DOMAIN: &str = "lab.cell";

/// The status of a call that the core refused or that failed.
pub(super) fn failed(error: CallError) -> Status {
    let (code, reason) = match &error {
        CallError::UnknownDevice(_) => (Code::NotFound, "UNKNOWN_DEVICE"),
        CallError::NotOffered { .. } => (Code::FailedPrecondition, "CAPABILITY_NOT_OFFERED"),
        CallError::Capability(error) => match error {
            CapabilityError::OutOfRange(_) => (Code::OutOfRange, "OUT_OF_RANGE"),
            CapabilityError::Resolution(_) => (Code::InvalidArgument, "OFF_STEP"),
            CapabilityError::NoSuchPort(_) => (Code::OutOfRange, "NO_SUCH_PORT"),
            CapabilityError::Busy => (Code::FailedPrecondition, "DEVICE_BUSY"),
            CapabilityError::Unavailable(_) => (Code::Unavailable, "DEVICE_UNAVAILABLE"),
            CapabilityError::Device(_) => (Code::Internal, "DEVICE_ERROR"),
            // Not `Unavailable`, which invites a retry: only a person can put it right.
            CapabilityError::NeedsConfirmation => {
                (Code::FailedPrecondition, "DEVICE_NEEDS_CONFIRMATION")
            }
        },
    };
    status(code, reason, error.to_string())
}

/// The value of the request's `field`, refused when unset: it would otherwise be read as 0, which can be a valid value.
pub(super) fn required(value: Option<f64>, field: &str) -> Result<f64, Status> {
    value.ok_or_else(|| {
        status(
            Code::InvalidArgument,
            "MISSING_VALUE",
            format!("{field} is not set"),
        )
    })
}

/// The status of a request whose number is no value of its quantity, whatever the device.
pub(super) fn invalid(error: InvalidQuantity) -> Status {
    status(Code::InvalidArgument, "INVALID_VALUE", error.to_string())
}

fn status(code: Code, reason: &str, message: String) -> Status {
    let details = ErrorDetails::with_error_info(reason, DOMAIN, []);
    Status::with_error_details(code, message, details)
}

#[cfg(test)]
mod tests {
    use lab_capabilities::NoSuchPort;
    use lab_quantities::{Limits, Temperature};

    use super::*;

    #[test]
    fn each_failure_has_its_own_status_and_reason() {
        let limits = Limits {
            min: Temperature::from_whole_celsius(25),
            max: Temperature::from_whole_celsius(310),
            step: Some(Temperature::from_whole_celsius(1)),
        };
        let refused = |celsius| {
            let target = Temperature::from_celsius(celsius).expect("a temperature");
            let error = limits.check(target).expect_err("off the limits");
            failed(CapabilityError::from(error).into())
        };
        let not_offered = CallError::NotOffered {
            device: "rct-1".parse().expect("a valid ID"),
            capability: "stirring",
        };
        let not_a_number = Temperature::from_celsius(f64::NAN).expect_err("NaN");
        for (status, code, reason) in [
            (
                failed(CallError::UnknownDevice("rct-9".into())),
                Code::NotFound,
                "UNKNOWN_DEVICE",
            ),
            (
                failed(not_offered),
                Code::FailedPrecondition,
                "CAPABILITY_NOT_OFFERED",
            ),
            (refused(311.0), Code::OutOfRange, "OUT_OF_RANGE"),
            (refused(80.5), Code::InvalidArgument, "OFF_STEP"),
            (
                failed(CapabilityError::from(NoSuchPort { port: 7, ports: 6 }).into()),
                Code::OutOfRange,
                "NO_SUCH_PORT",
            ),
            (
                failed(CapabilityError::Busy.into()),
                Code::FailedPrecondition,
                "DEVICE_BUSY",
            ),
            (
                failed(CapabilityError::Unavailable("gone".into()).into()),
                Code::Unavailable,
                "DEVICE_UNAVAILABLE",
            ),
            (
                failed(CapabilityError::Device("nonsense".into()).into()),
                Code::Internal,
                "DEVICE_ERROR",
            ),
            (
                failed(CapabilityError::NeedsConfirmation.into()),
                Code::FailedPrecondition,
                "DEVICE_NEEDS_CONFIRMATION",
            ),
            (
                required(None, "target_celsius").expect_err("unset"),
                Code::InvalidArgument,
                "MISSING_VALUE",
            ),
            (
                invalid(not_a_number),
                Code::InvalidArgument,
                "INVALID_VALUE",
            ),
        ] {
            assert_eq!(status.code(), code, "{status}");
            let details = status.get_error_details();
            let info = details.error_info().expect("an ErrorInfo");
            assert_eq!(
                (info.reason.as_str(), info.domain.as_str()),
                (reason, DOMAIN)
            );
            assert!(!status.message().is_empty(), "{reason} says nothing");
        }
    }
}
