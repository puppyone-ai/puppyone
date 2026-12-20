//! Offline frames for `billing-fixture:<case>`: only the dev-capture binary.
use super::*;
impl Surface {
    pub(crate) fn install_billing_lab(&mut self, case: &str, cx: &mut Context<Self>) {
        self.install_plan_lab(
            match case {
                "hours" | "success" | "past-due" | "storage-pro" => "pro",
                "hours-member" | "stop" => "team",
                "seat" => "people",
                _ => "choose",
            },
            cx,
        );
        let page = &mut self.plan_page;
        page.controller.operations_loaded = Some(true);
        if case == "past-due" {
            page.snapshot.summary.as_mut().unwrap().status = "past_due".into();
        }
        if case == "paused" {
            page.controller.disabled = true;
        }
        if case.starts_with("storage")
            && let Some(usage) = page.snapshot.usage.as_mut()
        {
            usage.storage.logical_bytes = usage.storage.limit_bytes.unwrap_or_default();
            usage.storage.threshold_percent = 100;
        }
        if matches!(case, "member" | "hours-member" | "projects-member") {
            page.snapshot.can_manage_billing = Some(false);
            page.snapshot.usage = None;
            page.snapshot.summary = None;
        }
        if let Some(usage) = page.snapshot.usage.as_mut() {
            let r = &mut usage.runtime;
            r.available_units = 0;
            r.reserved_units = 0;
            r.consumed_units = r.granted_units;
            if let Some(a) = r.allowance.as_mut() {
                a.reserved_units = 0;
                a.consumed_units = a.granted_units;
            }
        }
        if let Some(q) = &mut page.controller.quote
            && case != "seat"
        {
            q.target_seats = 1;
            q.target_amount_cents = 2000;
            q.delta_amount_cents = 2000;
            page.controller.seats = 1;
        }
        if case == "waiting" {
            page.controller.polling = Some("lab".into());
            page.controller.receipt = Some(Receipt {
                id: "lab".into(),
                quote: Box::new(page.controller.quote.take().unwrap()),
            });
            page.controller.checkout_url = Some("https://checkout.example/fixture".into());
        }
        let intent = match case {
            "hours" | "hours-member" | "hours-free" => Hours("project".into()),
            "projects" | "projects-member" => Projects("o1".into()),
            "storage" | "storage-pro" => Storage("o1".into()),
            "seat" => Seats {
                operation: "lab".into(),
                seats: 5,
            },
            "stop" => Stop,
            "credit" => Credit,
            _ => Screen {
                target: ConnectionTarget::Remote("peer".into()),
                name: "ThinkPad".into(),
            },
        };
        self.install_prompt(intent, "lab".into(), Some("o1".into()), None, cx);
        let p = self.billing_prompt.as_mut().unwrap();
        p.seeded = true;
        p.complete = case == "success";
        if p.complete {
            p.resume = Some(Rc::new(|_| {}));
            p.submitted = true;
        }
    }
}
