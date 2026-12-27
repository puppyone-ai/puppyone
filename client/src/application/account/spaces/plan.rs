//! Owner actions are tied to one confirmed selection. GPUI supplies the
//! reviewed values and idempotency key; it never chooses the request target.
use super::{Space, require};
use crate::cloud_access::{
    billing::{self, AddOnChange, Operation, Quote},
    services::{Error, Result},
};

impl Space {
    fn plan_owner(&self) -> Result<()> {
        require(self.current())?;
        let access = self.billing.access(&self.id)?;
        require(self.current() && access.can_manage_billing)
    }

    pub fn plan_operations(&self) -> Result<Vec<Operation>> {
        require(self.current())?;
        self.billing.operations(&self.id)
    }

    pub fn plan_operation(&self, id: &str) -> Result<Operation> {
        require(self.current())?;
        self.billing.operation(&self.id, id)
    }

    pub fn quote_plan(&self, plan: &str, seats: u64, key: String) -> Result<Quote> {
        self.plan_owner()?;
        self.billing.quote_plan(&self.id, plan, seats, key)
    }

    pub fn quote_seats(&self, seats: u64, operation: Option<&str>, key: String) -> Result<Quote> {
        self.plan_owner()?;
        self.billing.quote_seats(&self.id, seats, operation, key)
    }

    pub fn confirm_quote(
        &self,
        quote: &Quote,
        expected: Option<&str>,
        key: String,
    ) -> Result<(Option<String>, Operation)> {
        require(quote.org_id == self.id)?;
        self.plan_owner()?;
        if !billing::quote_live(quote, chrono::Utc::now()) {
            return Err(Error::Invalid(billing::EXPIRED));
        }
        let (url, returned, operation) = if quote.application_mode == "checkout" {
            let (url, returned, operation) =
                self.billing.checkout(&self.id, quote, expected, key)?;
            (Some(url), returned, operation)
        } else {
            let (returned, operation) = self.billing.apply(&self.id, quote, expected, key)?;
            (None, returned, operation)
        };
        if !billing::same_quote(&returned, quote, &self.id)
            || !billing::operation_matches(&operation, quote, &self.id, expected)
        {
            return Err(Error::Invalid(billing::MISMATCH));
        }
        Ok((url, operation))
    }

    pub fn renewal(&self, renew: bool, key: String) -> Result<()> {
        self.plan_owner()?;
        if renew {
            self.billing.resume_renewal(&self.id, key)
        } else {
            self.billing.stop_renewal(&self.id, key)
        }
    }

    pub fn remove_add_on(&self, id: &str, key: String) -> Result<AddOnChange> {
        self.plan_owner()?;
        self.billing.change_add_on(&self.id, id, 0, key)
    }

    pub fn billing_portal(&self, key: String) -> Result<String> {
        self.plan_owner()?;
        self.billing.portal(&self.id, key)
    }
}
