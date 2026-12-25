//! The cell API: the gRPC service in `proto/lab/cell/v1`, translated onto the gateway's core.

use lab_capabilities::{Capability, HEATING_VERSION, STIRRING_VERSION};

use crate::cell::Availability;
use crate::cell::description::CellDescription;

/// The types generated from the protos, for the server and for Rust clients.
#[allow(
    clippy::all,
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    missing_docs,
    reason = "generated, not our code"
)]
pub mod proto {
    tonic::include_proto!("lab.cell.v1");
}

/// The description as the cell API sends it: the one place that knows both the core's types and the proto's.
pub fn to_proto(description: &CellDescription) -> proto::CellDescription {
    proto::CellDescription {
        id: description.id.clone(),
        devices: description
            .devices
            .iter()
            .map(|device| {
                let availability = match device.availability {
                    Availability::Available => proto::Availability::Available,
                    Availability::Recovering => proto::Availability::Recovering,
                    Availability::Unavailable => proto::Availability::Unavailable,
                };
                let mut capabilities = proto::Capabilities::default();
                for capability in &device.capabilities {
                    match *capability {
                        Capability::Heating(limits) => {
                            capabilities.heating = Some(proto::HeatingCapability {
                                version: HEATING_VERSION,
                                min_celsius: limits.target.min.as_celsius(),
                                max_celsius: limits.target.max.as_celsius(),
                                step_celsius: limits.target.step.map(|step| step.as_celsius()),
                            });
                        }
                        Capability::Stirring(limits) => {
                            capabilities.stirring = Some(proto::StirringCapability {
                                version: STIRRING_VERSION,
                                min_rpm: limits.target.min.as_rpm(),
                                max_rpm: limits.target.max.as_rpm(),
                                step_rpm: limits.target.step.map(|step| step.as_rpm()),
                            });
                        }
                    }
                }
                proto::DeviceDescription {
                    id: device.id.to_string(),
                    kind: device.kind.to_owned(),
                    availability: availability.into(),
                    capabilities: Some(capabilities),
                }
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use lab_capabilities::{HeatingLimits, StirringLimits};
    use lab_quantities::{Limits, RotationalSpeed, Temperature};

    use super::*;
    use crate::cell::description::DeviceDescription;

    fn cell(devices: Vec<DeviceDescription>) -> CellDescription {
        CellDescription {
            id: "demo".into(),
            devices,
        }
    }

    fn device(availability: Availability, capabilities: Vec<Capability>) -> DeviceDescription {
        DeviceDescription {
            id: "rct-1".parse().expect("a valid ID"),
            kind: "ika_rct_digital",
            availability,
            capabilities,
        }
    }

    #[cfg(feature = "ika-rct-digital")]
    #[test]
    fn the_rct_digital_is_sent_with_every_field_of_its_description() {
        use crate::cell::actor::Driver;
        use lab_drivers::ika::rct_digital::RctDigitalDriver;

        let description = cell(vec![device(
            Availability::Available,
            RctDigitalDriver::capabilities(),
        )]);

        assert_eq!(
            to_proto(&description),
            proto::CellDescription {
                id: "demo".into(),
                devices: vec![proto::DeviceDescription {
                    id: "rct-1".into(),
                    kind: "ika_rct_digital".into(),
                    availability: proto::Availability::Available.into(),
                    capabilities: Some(proto::Capabilities {
                        heating: Some(proto::HeatingCapability {
                            version: 1,
                            min_celsius: 25.0,
                            max_celsius: 310.0,
                            step_celsius: Some(1.0),
                        }),
                        stirring: Some(proto::StirringCapability {
                            version: 1,
                            min_rpm: 0.0,
                            max_rpm: 1500.0,
                            step_rpm: Some(1.0),
                        }),
                    }),
                }],
            }
        );
    }

    #[test]
    fn limits_without_a_step_leave_it_unset() {
        let heating = Capability::Heating(HeatingLimits {
            target: Limits {
                min: Temperature::from_whole_celsius(25),
                max: Temperature::from_whole_celsius(100),
                step: None,
            },
        });
        let stirring = Capability::Stirring(StirringLimits {
            target: Limits {
                min: RotationalSpeed::from_whole_rpm(0),
                max: RotationalSpeed::from_whole_rpm(1000),
                step: None,
            },
        });

        let sent = to_proto(&cell(vec![device(
            Availability::Available,
            vec![heating, stirring],
        )]));

        let capabilities = sent.devices[0].capabilities.expect("capabilities");
        assert_eq!(capabilities.heating.expect("heating").step_celsius, None);
        assert_eq!(capabilities.stirring.expect("stirring").step_rpm, None);
    }

    #[test]
    fn a_device_without_a_capability_is_sent_without_it() {
        let stirring = Capability::Stirring(StirringLimits {
            target: Limits {
                min: RotationalSpeed::from_whole_rpm(0),
                max: RotationalSpeed::from_whole_rpm(1000),
                step: None,
            },
        });

        let sent = to_proto(&cell(vec![device(Availability::Available, vec![stirring])]));

        let capabilities = sent.devices[0].capabilities.expect("capabilities");
        assert_eq!(capabilities.heating, None);
        assert!(capabilities.stirring.is_some());
    }

    #[test]
    fn each_availability_is_sent_as_its_own_value() {
        for (availability, sent) in [
            (Availability::Available, proto::Availability::Available),
            (Availability::Recovering, proto::Availability::Recovering),
            (Availability::Unavailable, proto::Availability::Unavailable),
        ] {
            let description = to_proto(&cell(vec![device(availability, Vec::new())]));
            assert_eq!(
                description.devices[0].availability(),
                sent,
                "{availability}"
            );
        }
    }
}
