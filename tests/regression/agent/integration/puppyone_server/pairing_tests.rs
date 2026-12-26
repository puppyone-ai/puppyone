use super::*;

#[test]
fn pairing_lends_only_the_pinned_registration_to_the_host() {
    let (broker, _) = po_workspace::cloud::auth::responding_account_fixture(Arc::new(|req| {
        assert_eq!(req.path, "/hosts/devices");
        assert_eq!(req.method.as_str(), "POST");
        Ok(json!({"registered":true}))
    }));
    let binding = broker.signed_in_binding().unwrap();
    let login = Login::default();
    let machine = Arc::new(OnceLock::new());
    let call = handler(login.clone(), machine.clone());
    runtime().block_on(async {
        assert!(call("session".into(),Value::Null).await.is_err());
        machine.get_or_init(||json!("this-machine"));
        login.get_or_init(||(broker,binding));
        let who=call("session".into(),Value::Null).await.unwrap();
        let registration=json!({"expected":who,"route":"/hosts/devices","init":{"method":"POST","body":{"identity":{"device_id":"this-machine"}}}});
        for (field,value) in [("/expected/user_id","different"),("/route","/hosts"),("/init/method","GET"),("/init/body/identity/device_id","other")]{
            let mut changed=registration.clone();
            *changed.pointer_mut(field).unwrap()=json!(value);
            assert!(call("api".into(),changed).await.is_err());
        }
        assert_eq!(call("api".into(),registration).await.unwrap()["registered"],true);
    });
}
