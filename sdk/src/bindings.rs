wit_bindgen::generate!({
    world: "bank-transaction-import",
    path: "wit",
    pub_export_macro: true,
    default_bindings_module: "hedjr_plugin_sdk::bindings",
});

/// The trade importer world, generated separately: it exports a different
/// interface, and so needs its own copy of the shared types.
pub mod trade {
    wit_bindgen::generate!({
        world: "investment-trade-import",
        path: "wit",
        pub_export_macro: true,
        default_bindings_module: "hedjr_plugin_sdk::bindings::trade",
    });
}

/// The notification world, with web requests.
pub mod notification {
    wit_bindgen::generate!({
        world: "notification-delivery",
        path: "wit",
        pub_export_macro: true,
        default_bindings_module: "hedjr_plugin_sdk::bindings::notification",
    });
}

/// The price world, with its own copy of the web requests.
pub mod prices {
    wit_bindgen::generate!({
        world: "investment-prices",
        path: "wit",
        pub_export_macro: true,
        default_bindings_module: "hedjr_plugin_sdk::bindings::prices",
    });
}
