#![allow(dead_code)]

use commy_core::{Identity, IdentityKey};
use commy_privacy::{DeviceKey, DeviceList, LocalDevice, OneTimeKey, Recipient, SignedDeviceList};

pub const NOW_MS: i64 = 1_790_000_000_000;

pub struct Person {
    pub identity: Identity,
    pub devices: Vec<LocalDevice>,
    pub list: SignedDeviceList,
    pub offered: Vec<Vec<OneTimeKey>>,
}

impl Person {
    pub fn new(device_count: usize) -> Self {
        let identity = Identity::generate();
        let account = identity.public();
        let mut devices: Vec<LocalDevice> = (0..device_count).map(|_| LocalDevice::new()).collect();
        let mut list = DeviceList::first(account, devices[0].record(&account, NOW_MS));
        for device in &devices[1..] {
            list = list.with_device(device.record(&account, NOW_MS));
        }
        let offered = devices.iter_mut().map(|device| device.fresh_one_time_keys(5)).collect();
        let list = list.sign(&identity).expect("own devices sign");
        Self { identity, devices, list, offered }
    }

    pub fn account(&self) -> IdentityKey {
        self.identity.public()
    }

    pub fn device_key(&self, index: usize) -> DeviceKey {
        self.devices[index].key()
    }

    pub fn recipients(&self) -> Vec<Recipient> {
        self.devices.iter().map(|device| Recipient { account: self.account(), device: device.key() }).collect()
    }

    pub fn claim(&mut self, index: usize) -> OneTimeKey {
        self.offered[index].iter().position(|key| !key.fallback).map(|at| self.offered[index].remove(at)).expect("a one-time key is left")
    }
}

pub fn everyone(people: &[&Person]) -> Vec<Recipient> {
    people.iter().flat_map(|person| person.recipients()).collect()
}

pub fn introduce(from: &mut Person, from_index: usize, to: &mut Person) {
    for index in 0..to.devices.len() {
        let key = to.claim(index);
        from.devices[from_index].start_session(&to.list, &key).expect("signed key starts a session");
    }
}

pub fn introduce_own_devices(person: &mut Person, from_index: usize) {
    for index in 0..person.devices.len() {
        if index == from_index {
            continue;
        }
        let key = person.claim(index);
        let list = person.list.clone();
        person.devices[from_index].start_session(&list, &key).expect("signed key starts a session");
    }
}
