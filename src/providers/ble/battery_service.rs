//! GATT Battery Service (`0x180F` / `0x2A19`) helpers.

use std::pin::Pin;

use btleplug::{
    api::{CharPropFlags, Characteristic, Peripheral as _, ValueNotification},
    platform::Peripheral,
};
use futures_util::stream::Stream;
use thiserror::Error;
use uuid::Uuid;

/// Battery Service.
pub const BATTERY_SERVICE_UUID: Uuid = Uuid::from_u128(0x0000_180f_0000_1000_8000_0080_5f9b_34fb);
/// Battery Level characteristic.
pub const BATTERY_LEVEL_UUID: Uuid = Uuid::from_u128(0x0000_2a19_0000_1000_8000_0080_5f9b_34fb);

/// Notification stream produced by a subscribed Battery Level characteristic.
pub type Notifications = Pin<Box<dyn Stream<Item = ValueNotification> + Send>>;

/// Failures while talking to the GATT Battery Service.
#[derive(Debug, Error)]
pub enum BatteryServiceError {
    #[error("Bluetooth GATT error: {0}")]
    Bluetooth(#[from] btleplug::Error),
}

/// Parses a Battery Level value (`0..=100`).
#[must_use]
pub fn parse_level(value: &[u8]) -> Option<u8> {
    value.first().copied().filter(|level| *level <= 100)
}

/// Reads the Battery Level characteristic of a connected peripheral.
///
/// Returns `Ok(None)` when the device is not connected or does not expose a
/// readable `0x2A19` characteristic. No connection is created here.
pub async fn read_level(peripheral: &Peripheral) -> Result<Option<u8>, BatteryServiceError> {
    if !peripheral.is_connected().await? {
        return Ok(None);
    }

    let Some(characteristic) = battery_level_characteristic(peripheral).await? else {
        return Ok(None);
    };
    if !characteristic.properties.contains(CharPropFlags::READ) {
        return Ok(None);
    }

    let value = peripheral.read(&characteristic).await?;
    Ok(parse_level(&value))
}

/// Subscribes to Battery Level notifications for a connected peripheral.
///
/// Returns `Ok(None)` when notifications are not supported or the device is
/// not connected. The stream must be polled for as long as the subscription is
/// needed; dropping it releases the subscription on the next disconnect.
pub async fn notification_stream(
    peripheral: &Peripheral,
) -> Result<Option<Notifications>, BatteryServiceError> {
    if !peripheral.is_connected().await? {
        return Ok(None);
    }

    let Some(characteristic) = battery_level_characteristic(peripheral).await? else {
        return Ok(None);
    };
    if !characteristic
        .properties
        .intersects(CharPropFlags::NOTIFY | CharPropFlags::INDICATE)
    {
        return Ok(None);
    }

    peripheral.subscribe(&characteristic).await?;
    let stream = peripheral.notifications().await?;
    Ok(Some(stream))
}

async fn battery_level_characteristic(
    peripheral: &Peripheral,
) -> Result<Option<Characteristic>, BatteryServiceError> {
    if peripheral.characteristics().is_empty() {
        peripheral.discover_services().await?;
    }
    Ok(peripheral
        .characteristics()
        .into_iter()
        .find(|characteristic| characteristic.uuid == BATTERY_LEVEL_UUID))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_battery_level_values() {
        assert_eq!(parse_level(&[0]), Some(0));
        assert_eq!(parse_level(&[73]), Some(73));
        assert_eq!(parse_level(&[100]), Some(100));
    }

    #[test]
    fn rejects_invalid_levels() {
        assert_eq!(parse_level(&[]), None);
        assert_eq!(parse_level(&[101]), None);
        assert_eq!(parse_level(&[255]), None);
    }

    #[test]
    fn uses_the_standard_battery_service_uuids() {
        assert_eq!(
            BATTERY_SERVICE_UUID.to_string(),
            "0000180f-0000-1000-8000-00805f9b34fb"
        );
        assert_eq!(
            BATTERY_LEVEL_UUID.to_string(),
            "00002a19-0000-1000-8000-00805f9b34fb"
        );
    }
}
