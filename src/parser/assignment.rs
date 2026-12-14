// SPDX-License-Identifier: BSD-3-Clause
//! Validate the cover grammar once the following token distinguishes an
//! assignment pattern from an array or object literal. Keep expression IDs
//! so targets can contain calls, private names, super, await and yield.

use super::*;

#[derive(Default)]
pub(super) struct Cover {
    pub grouped: HashSet<ExprId>,
    pub escaped_keywords: HashSet<ExprId>,
    pub comma_after_rest: HashSet<ExprId>,
    literal_errors: std::collections::BTreeMap<usize, ParseError>,
}

impl Cover {
    pub fn literal_error(&mut self, start: Position, error: ParseError) {
        self.literal_errors.entry(start.offset).or_insert(error);
    }

    pub fn finish(&mut self) -> Parsed<()> {
        match self.literal_errors.pop_first() {
            Some((_, error)) => Err(error),
            None => Ok(()),
        }
    }
}

impl ExprKind {
    pub(crate) fn is_pattern(&self) -> bool {
        matches!(
            self,
            Self::Array(_) | Self::Object(_) | Self::ObjectLiteral(_)
        )
    }
}

impl Program {
    pub(crate) fn assignment_element(&self, id: ExprId) -> (ExprId, Option<ExprId>) {
        if let ExprKind::Assignment {
            op: AssignOp::Assign,
            target,
            value,
        } = self.expr(id).kind
        {
            (target, Some(value))
        } else {
            (id, None)
        }
    }
}

impl Parser<'_> {
    pub(super) fn check_assignment_target(&mut self, id: ExprId) -> Parsed<()> {
        if !self.program.expr(id).kind.is_pattern() {
            return self.check_simple_target(id);
        }
        // Only descend through pattern positions. In particular a computed
        // key, member base or initializer may contain an ordinary literal.
        let mut patterns = Vec::new();
        self.pattern_target(id, &mut patterns)?;
        for offset in patterns {
            self.cover.literal_errors.remove(&offset);
        }
        Ok(())
    }

    fn pattern_element(&self, id: ExprId, patterns: &mut Vec<usize>) -> Parsed<()> {
        let (target, init) = self.program.assignment_element(id);
        if init.is_some() && self.cover.grouped.contains(&id) {
            return self.check_target(id);
        }
        self.pattern_target(target, patterns)
    }

    fn check_rest(&self, target: ExprId) -> Parsed<()> {
        if self.cover.comma_after_rest.contains(&target) {
            return Err(ParseError {
                span: self.program.expr(target).span,
                message: "rest element must be last without a trailing comma".into(),
            });
        }
        Ok(())
    }

    fn pattern_target(&self, id: ExprId, patterns: &mut Vec<usize>) -> Parsed<()> {
        if self.cover.grouped.contains(&id) {
            return self.check_target(id);
        }
        let expr = self.program.expr(id);
        match &expr.kind {
            ExprKind::Array(elements) => {
                for &element in elements.iter().flatten() {
                    if let ExprKind::Spread(target) = self.program.expr(element).kind {
                        self.check_rest(target)?;
                        self.pattern_target(target, patterns)?;
                    } else {
                        self.pattern_element(element, patterns)?;
                    }
                }
            }
            ExprKind::Object(properties) => {
                patterns.push(expr.span.start.offset);
                for (_, value) in properties {
                    self.pattern_element(*value, patterns)?;
                }
            }
            ExprKind::ObjectLiteral(properties) => {
                patterns.push(expr.span.start.offset);
                for property in properties {
                    match *property {
                        ObjectProperty::Data { value, .. } | ObjectProperty::Prototype(value) => {
                            self.pattern_element(value, patterns)?
                        }
                        ObjectProperty::Shorthand(target) => {
                            if self.cover.escaped_keywords.contains(&target) {
                                return Err(ParseError {
                                    span: self.program.expr(target).span,
                                    message: "invalid escaped assignment target".into(),
                                });
                            }
                            self.check_target(target)?;
                        }
                        ObjectProperty::Spread(target) => {
                            self.check_rest(target)?;
                            self.check_target(target)?;
                        }
                        ObjectProperty::Method { .. } => return self.check_target(id),
                    }
                }
            }
            _ => return self.check_target(id),
        }
        Ok(())
    }
}
