// SPDX-License-Identifier: BSD-3-Clause
//! Non-invoking guards for ordinary date inputs. A failed guard leaves
//! every observable read and coercion to the generated conversion frame.
use super::*;

impl Realm {
    fn absent_on(&self, objects: &[Value], key: &PropertyKey) -> Result<bool, Error> {
        for id in objects {
            if self
                .space
                .get_own_property(*id, key)
                .map_err(|_| Error::Heap)?
                .is_some()
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn date_parent(&self, id: Value) -> Result<Option<Value>, Error> {
        self.space.get_prototype_of(id).map_err(|_| Error::Heap)
    }

    /// ToPrimitive with the string hint checks @@toPrimitive first and
    /// then toString. Prove both lookups on the exact local prototype chain.
    pub(in crate::interpreter) fn plain_date_string(
        self: &Rc<Self>,
        value: &R,
    ) -> Result<Option<R>, Error> {
        let R::Object(object) = value else {
            return Ok(None);
        };
        let id = object.identity();
        let Some(date) = self.temporal_slots.plain_dates.get(id) else {
            return Ok(None);
        };
        let roots = self.prototypes()?;
        let proto = roots.temporal_roots.plain_date_prototype;
        let key = PropertyKey::from("toString");
        if self.date_parent(id)? != Some(proto)
            || self.date_parent(proto)? != Some(roots.object)
            || self.date_parent(roots.object)?.is_some()
            || !self.absent_on(&[id], &key)?
            || !self.absent_on(
                &[id, proto, roots.object],
                &self
                    .well_known_key(WellKnown::ToPrimitive)
                    .map_err(|_| Error::Heap)?,
            )?
        {
            return Ok(None);
        }
        let Some(crate::property::Property::Data { value, .. }) = self
            .space
            .get_own_property(proto, &key)
            .map_err(|_| Error::Heap)?
        else {
            return Ok(None);
        };
        let method = HostConstructor::Builtin(BuiltinFrame::TemporalPlainDateMethod("toString"));
        if self.host_constructors.borrow().get(&value) != Some(&method) {
            return Ok(None);
        }
        Ok(Some(R::text(&format_plain_date(
            date,
            ShowCalendarName::Auto,
        ))))
    }
}

impl Runtime<'_> {
    /// Integer date bags with no options need no calls into JS. Require
    /// ordinary data for required fields and rule out inherited optional
    /// fields before passing the same ordered tuple to CalendarDateFromFields.
    pub(super) fn integer_date_bag(&self, item: &R, options: &R) -> Result<Option<[R; 8]>, Error> {
        let Some(object) = Realm::ordinary_for_cache(item) else {
            return Ok(None);
        };
        if !is_undefined(options) || self.calendar_slot(item).is_some() {
            return Ok(None);
        }
        let id = object.identity();
        let root = self.realm.prototypes()?.object;
        if self.realm.date_parent(id)?.is_some_and(|p| p != root)
            || self.realm.date_parent(root)?.is_some()
        {
            return Ok(None);
        }
        for name in ["monthCode", "era", "eraYear"] {
            if !self.realm.absent_on(&[id, root], &name.into())? {
                return Ok(None);
            }
        }
        let undef = R::from(Word::UNDEFINED);
        let calendar = match object.own_data(&"calendar".into()) {
            Ok(value)
                if is_undefined(&value)
                    || (value.is_string_like() && validated_calendar(&value).is_ok()) =>
            {
                value
            }
            Err(Error::Property) if self.realm.absent_on(&[id, root], &"calendar".into())? => {
                undef.clone()
            }
            _ => return Ok(None),
        };
        let integer = |name: &str| {
            let value = object.own_data(&name.into()).ok()?;
            let n = value.as_scalar()?.as_number()?;
            (n.fract() == 0.0 && (name == "year" || n > 0.0)).then_some(value)
        };
        let (Some(day), Some(month), Some(year)) =
            (integer("day"), integer("month"), integer("year"))
        else {
            return Ok(None);
        };
        Ok(Some([
            day,
            month,
            undef.clone(),
            year,
            undef.clone(),
            calendar,
            undef.clone(),
            undef,
        ]))
    }
}
