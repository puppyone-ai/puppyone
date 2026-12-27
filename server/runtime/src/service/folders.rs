use super::{Execution, Owner, ServerService};
use serde::Serialize;
use serde_json::Value;
use std::path::Path;

pub(super) fn control(
    server: &ServerService,
    method: &str,
    params: &Value,
) -> Result<Value, String> {
    let owner = || -> Result<Owner, String> {
        serde_json::from_value(params.clone()).map_err(|_| "Invalid device.".to_owned())
    };
    let text = |key: &str| params[key].as_str().unwrap_or_default().to_owned();
    fn value<T: Serialize>(result: Result<T, String>) -> Result<Value, String> {
        result.and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
    }
    match method {
        "registryList" => value(server.registry_list(&owner()?)),
        "registryHasActive" => value(server.registry_has_active(&owner()?)),
        "registryRegister" => server.registry_register(
            &text("deviceId"),
            Path::new(&text("rootPath")),
            &text("name"),
            params["writable"] == true,
        ),
        "registryEnableOwnerPath" => value(server.enable_owner_path(&owner()?, &text("folderId"))),
        "registrySetAccess" => value(server.registry_set_access(
            &owner()?,
            &text("folderId"),
            &text("name"),
            params["writable"] == true,
        )),
        "registrySetExecution" => value(server.registry_set_execution(
            &owner()?,
            &text("folderId"),
            Execution {
                terminal: params["terminal"] == true,
                git: params["git"] == true,
                agent: params["agent"] == true,
            },
        )),
        "registryRemove" => value(
            server
                .registry_remove(&text("deviceId"), &text("folderId"))
                .map(|r| r.is_some()),
        ),
        _ => Err("Unknown method.".into()),
    }
}
