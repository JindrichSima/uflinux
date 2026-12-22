use super::*;
use settings_core::power_limits::{Request, Status};

impl App {
    pub(super) fn invalidate_power_limits(self: &Rc<Self>) {
        self.power_limits_epoch
            .set(self.power_limits_epoch.get().wrapping_add(1));
        if self.view.borrow_mut().power_limits.take().is_some() {
            self.publish();
        }
    }

    async fn read_power_limits(&self, request: Request) -> Result<Status> {
        let reply = self.system(&SystemAction::PowerLimits { request }).await?;
        serde_json::from_value(reply).map_err(|_| crate::mark("Invalid power limit state").into())
    }

    pub(super) async fn power_limits(
        self: &Rc<Self>,
        request: &Request,
    ) -> Result<serde_json::Value> {
        let reading = matches!(request, Request::Status {});
        let reads = self.power_limits_reads.get();
        let _guard = self.power_limits_lock.lock().await;
        if reading
            && reads != self.power_limits_reads.get()
            && let Some(status) = &self.view.borrow().power_limits
        {
            return serde_json::to_value(status).map_err(|error| error.to_string());
        }
        let mut epoch = self.power_limits_epoch.get();
        let result = self.read_power_limits(request.clone()).await;
        let mut status = result.clone();
        // If a write failed, the hardware might still have accepted a different
        // value. If an event landed during the call, read after that event.
        if !reading && status.is_err() {
            epoch = self.power_limits_epoch.get();
            status = self.read_power_limits(Request::Status {}).await;
        }
        while epoch != self.power_limits_epoch.get() {
            epoch = self.power_limits_epoch.get();
            status = self.read_power_limits(Request::Status {}).await;
        }
        let status = status.unwrap_or_else(|_| Status {
            limits: Vec::new(),
            error: Some(crate::mark("Could not read device power limits").into()),
        });
        self.power_limits_reads
            .set(self.power_limits_reads.get().wrapping_add(1));
        if self.view.borrow().power_limits.as_ref() != Some(&status) {
            self.view.borrow_mut().power_limits = Some(status.clone());
            self.publish();
        }
        if !reading {
            result?;
        }
        serde_json::to_value(status).map_err(|error| error.to_string())
    }
}
