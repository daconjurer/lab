//! The `Stirring` service, `proto/lab/stirring/v1`: each call translated onto the cell's.

use lab_quantities::RotationalSpeed;
use tonic::{Request, Response, Status};

use super::proto::stirring::v1::stirring_server::Stirring;
use super::proto::stirring::v1::{
    GetStirringStateRequest, GetStirringStateResponse, SetTargetSpeedRequest,
    SetTargetSpeedResponse, StopStirringRequest, StopStirringResponse,
};
use super::status::{failed, invalid, required};
use crate::cell::Cell;

/// The `Stirring` service, which reaches the devices only through the cell's methods.
pub(super) struct StirringService {
    pub(super) cell: Cell,
}

#[tonic::async_trait]
impl Stirring for StirringService {
    async fn set_target_speed(
        &self,
        request: Request<SetTargetSpeedRequest>,
    ) -> Result<Response<SetTargetSpeedResponse>, Status> {
        let request = request.into_inner();
        let target = required(request.target_rpm, "target_rpm")?;
        let target = RotationalSpeed::from_rpm(target).map_err(invalid)?;
        self.cell
            .set_target_speed(&request.device_id, target)
            .await
            .map_err(failed)?;
        Ok(Response::new(SetTargetSpeedResponse {}))
    }

    async fn stop_stirring(
        &self,
        request: Request<StopStirringRequest>,
    ) -> Result<Response<StopStirringResponse>, Status> {
        self.cell
            .stop_stirring(&request.into_inner().device_id)
            .await
            .map_err(failed)?;
        Ok(Response::new(StopStirringResponse {}))
    }

    async fn get_stirring_state(
        &self,
        request: Request<GetStirringStateRequest>,
    ) -> Result<Response<GetStirringStateResponse>, Status> {
        let reading = self
            .cell
            .stirring_state(&request.into_inner().device_id)
            .map_err(failed)?;
        Ok(Response::new(GetStirringStateResponse {
            target_rpm: reading.state.target.as_rpm(),
            speed_rpm: reading.state.speed.as_rpm(),
            measured_at: Some(reading.at.into()),
        }))
    }
}
