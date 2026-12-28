//! The `Heating` service, `proto/lab/heating/v1`: each call translated onto the cell's.

use lab_quantities::Temperature;
use tonic::{Request, Response, Status};

use super::proto::heating::v1::heating_server::Heating;
use super::proto::heating::v1::{
    GetHeatingStateRequest, GetHeatingStateResponse, SetTargetTemperatureRequest,
    SetTargetTemperatureResponse, StopHeatingRequest, StopHeatingResponse,
};
use super::status::{failed, invalid, required};
use crate::cell::Cell;

/// The `Heating` service, which reaches the devices only through the cell's methods.
pub(super) struct HeatingService {
    pub(super) cell: Cell,
}

#[tonic::async_trait]
impl Heating for HeatingService {
    async fn set_target_temperature(
        &self,
        request: Request<SetTargetTemperatureRequest>,
    ) -> Result<Response<SetTargetTemperatureResponse>, Status> {
        let request = request.into_inner();
        let target = required(request.target_celsius, "target_celsius")?;
        let target = Temperature::from_celsius(target).map_err(invalid)?;
        self.cell
            .set_target_temperature(&request.device_id, target)
            .await
            .map_err(failed)?;
        Ok(Response::new(SetTargetTemperatureResponse {}))
    }

    async fn stop_heating(
        &self,
        request: Request<StopHeatingRequest>,
    ) -> Result<Response<StopHeatingResponse>, Status> {
        self.cell
            .stop_heating(&request.into_inner().device_id)
            .await
            .map_err(failed)?;
        Ok(Response::new(StopHeatingResponse {}))
    }

    async fn get_heating_state(
        &self,
        request: Request<GetHeatingStateRequest>,
    ) -> Result<Response<GetHeatingStateResponse>, Status> {
        let reading = self
            .cell
            .heating_state(&request.into_inner().device_id)
            .map_err(failed)?;
        Ok(Response::new(GetHeatingStateResponse {
            target_celsius: reading.state.target.as_celsius(),
            temperature_celsius: reading.state.temperature.as_celsius(),
            measured_at: Some(reading.at.into()),
        }))
    }
}
