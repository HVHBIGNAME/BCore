use crate::{
    context::PluginContext,
    events::{EventDispatcher, ServerEvent},
    Plugin,
};
use std::sync::{Arc, Mutex};

pub struct PluginManager {
    inner: Arc<Mutex<Inner>>,
}
struct Inner {
    plugins: Vec<Box<dyn Plugin>>,
    dispatcher: Arc<Mutex<EventDispatcher>>,
    enabled: bool,
}
impl Clone for PluginManager {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}
impl Default for PluginManager {
    fn default() -> Self {
        Self::new()
    }
}
impl PluginManager {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                plugins: Vec::new(),
                dispatcher: Arc::new(Mutex::new(EventDispatcher::default())),
                enabled: false,
            })),
        }
    }
    pub fn register(&self, plugin: Box<dyn Plugin>) {
        self.inner.lock().unwrap().plugins.push(plugin);
    }
    pub fn enable_all(&self) {
        let (mut plugins, dispatcher) = {
            let mut inner = self.inner.lock().unwrap();
            if inner.enabled {
                return;
            }
            (std::mem::take(&mut inner.plugins), inner.dispatcher.clone())
        };
        for plugin in &mut plugins {
            let mut ctx = PluginContext::new(dispatcher.clone());
            plugin.on_enable(&mut ctx);
        }
        let mut inner = self.inner.lock().unwrap();
        plugins.extend(std::mem::take(&mut inner.plugins));
        inner.plugins = plugins;
        inner.enabled = true;
    }
    pub fn disable_all(&self) {
        let mut plugins = {
            let mut inner = self.inner.lock().unwrap();
            if !inner.enabled {
                return;
            }
            std::mem::take(&mut inner.plugins)
        };
        for p in &mut plugins {
            p.on_disable();
        }
        let mut inner = self.inner.lock().unwrap();
        plugins.extend(std::mem::take(&mut inner.plugins));
        inner.plugins = plugins;
        inner.enabled = false;
    }
    pub fn fire_event(&self, event: ServerEvent) {
        let dispatcher = self.inner.lock().unwrap().dispatcher.clone();
        let handlers = dispatcher.lock().unwrap().snapshot();
        EventDispatcher::fire_handlers(&handlers, &event);
    }
    pub fn len(&self) -> usize {
        self.inner.lock().unwrap().plugins.len()
    }
}
