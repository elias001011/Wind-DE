//! Bluetooth pelo BlueZ.

use crate::bus::{self, Props, PropsExt};
use gtk::gio;
use gtk::glib::{self, prelude::*};
use std::collections::HashMap;

const BLUEZ: &str = "org.bluez";

#[derive(Clone, Default, Debug)]
pub struct Status {
    pub adapter: Option<String>,
    pub on: bool,
    pub devices: Vec<Device>,
}

#[derive(Clone, Debug)]
pub struct Device {
    path: String,
    pub name: String,
    pub connected: bool,
    pub battery: Option<u32>,
}

pub async fn status(c: &gio::DBusConnection) -> Status {
    let mut s = Status::default();
    let Ok(v) = bus::call(c, &bus::object(BLUEZ, "/"), "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", None).await else {
        return s;
    };
    for entry in v.child_value(0).iter() {
        let path = entry.child_value(0).str().unwrap_or_default().to_string();
        let Some(ifaces) = entry.child_value(1).get::<HashMap<String, Props>>() else { continue };
        if let Some(a) = ifaces.get("org.bluez.Adapter1")
            && s.adapter.is_none()
        {
            s.on = a.flag("Powered");
            s.adapter = Some(path.clone());
        }
        if let Some(d) = ifaces.get("org.bluez.Device1")
            && d.flag("Paired")
        {
            s.devices.push(Device {
                name: Some(d.text("Alias")).filter(|n| !n.is_empty()).unwrap_or_else(|| d.text("Name")),
                connected: d.flag("Connected"),
                battery: ifaces.get("org.bluez.Battery1").map(|b| b.uint("Percentage")),
                path,
            });
        }
    }
    s.devices.sort_by_key(|d| (!d.connected, d.name.to_lowercase()));
    s
}

pub fn watch(c: &gio::DBusConnection, f: impl Fn() + 'static) -> bus::Watch {
    bus::watch(c, BLUEZ, None, None, f)
}

pub async fn set_power(c: &gio::DBusConnection, adapter: &str, on: bool) -> Result<(), glib::Error> {
    bus::set(c, &bus::object(BLUEZ, adapter), "org.bluez.Adapter1", "Powered", on.to_variant()).await
}

pub async fn toggle_device(c: &gio::DBusConnection, d: &Device) -> Result<(), glib::Error> {
    let method = if d.connected { "Disconnect" } else { "Connect" };
    bus::call(c, &bus::object(BLUEZ, d.path.as_str()), "org.bluez.Device1", method, None).await.map(|_| ())
}
