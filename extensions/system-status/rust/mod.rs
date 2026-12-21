mod collector;
use crate::runtime::{blocking, ServiceResult};
use collector::{StatusMeter, SystemProbe, SystemSnapshot, SystemStaticInfo};
use std::sync::Arc;

#[uniffi::export]
pub async fn open_status_meter() -> ServiceResult<Arc<StatusMeter>> {
    blocking(|| StatusMeter::new().map(Arc::new)).await
}

#[uniffi::export]
impl StatusMeter {
    pub async fn menu_line(
        self: Arc<Self>,
        sample_temp: bool,
        previous: Option<f32>,
    ) -> ServiceResult<MenuSample> {
        blocking(move || {
            let temperature = if sample_temp {
                self.temperature()
            } else {
                previous
            };
            Ok(MenuSample {
                line: self.line(temperature),
                temperature,
            })
        })
        .await
    }
}

#[derive(uniffi::Record)]
pub struct MenuSample {
    pub line: String,
    pub temperature: Option<f32>,
}

#[uniffi::export]
pub async fn open_system_probe() -> ServiceResult<Arc<SystemProbe>> {
    blocking(|| {
        let probe = SystemProbe::new()?;
        probe.prime();
        Ok(Arc::new(probe))
    })
    .await
}

#[uniffi::export]
impl SystemProbe {
    pub async fn details(self: Arc<Self>) -> ServiceResult<SystemStaticInfo> {
        blocking(move || Ok(self.hardware())).await
    }
    pub async fn snapshot(self: Arc<Self>) -> ServiceResult<SystemSnapshot> {
        blocking(move || objc2::rc::autoreleasepool(|_| Ok(self.current()))).await
    }
}
