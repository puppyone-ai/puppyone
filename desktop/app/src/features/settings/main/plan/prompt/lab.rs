//! Offline frames for `billing-fixture:<case>`: only the dev-capture binary.
use super::*;
impl Surface {
    pub(crate) fn install_billing_lab(&mut self, case: &str, cx: &mut Context<Self>) {
        self.install_plan_lab(
            match case {
                "hours" | "hours-member" | "stop" | "success" => "team",
                "seat" => "people",
                _ => "choose",
            },
            cx,
        );
        let page = &mut self.plan_page;
        page.controller.operations_loaded = Some(true);
        if matches!(case, "member" | "hours-member") {
            page.snapshot.can_manage_billing = Some(false);
            page.snapshot.usage = None;
            page.snapshot.summary = None;
        }
        if case == "hours"
            && let Some(summary) = page.snapshot.summary.as_mut()
        {
            summary.add_ons = None;
        }
        if let Some(usage) = page.snapshot.usage.as_mut() {
            let r = &mut usage.runtime;
            if case == "hours" {
                r.granted_units = 7200;
                if let Some(a) = &mut r.allowance {
                    a.granted_units = 7200;
                }
            }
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
            page.controller.receipt = Some(Receipt::Plan {
                id: "lab".into(),
                quote: Box::new(page.controller.quote.take().unwrap()),
            });
            page.controller.checkout_url = Some("https://checkout.example/fixture".into());
        }
        let intent = match case {
            "hours" | "hours-member" | "hours-free" => Hours("project".into()),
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
