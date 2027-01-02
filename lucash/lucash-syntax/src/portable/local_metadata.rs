//! Storage lifetime facts for generated local and record declarations.

use super::LowerState;
use crate::typed_local;

impl LowerState<'_> {
    pub(super) fn record_local_kind(
        &mut self,
        line: usize,
        name: &str,
        kind: typed_local::PortableLocal,
    ) -> Option<()> {
        match kind {
            typed_local::PortableLocal::Array => {
                self.meta.array_names.insert(name.to_owned());
            }
            typed_local::PortableLocal::Record => self.register_record(line, name)?,
            typed_local::PortableLocal::Scalar => {
                self.meta.scalar_vars.insert(name.to_owned());
            }
            typed_local::PortableLocal::Status => {
                self.meta
                    .status_lines
                    .entry(line)
                    .or_default()
                    .insert(name.to_owned());
                self.meta.scalar_vars.insert(name.to_owned());
            }
        }
        Some(())
    }

    pub(super) fn register_record(&mut self, line: usize, name: &str) -> Option<()> {
        if !self.prefix.record_site(line)
            || self
                .meta
                .record_lines
                .insert(name.to_owned(), line)
                .is_some()
        {
            return None;
        }
        self.meta.array_names.insert(name.to_owned());
        Some(())
    }
}
