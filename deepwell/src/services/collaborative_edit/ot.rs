/*
 * services/collaborative_edit/ot.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program. If not, see <http://www.gnu.org/licenses/>.
 */

use crate::error::prelude::{Error, ErrorType, Result};

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum TextComponent {
    Retain(usize),
    Insert(String),
    Delete(usize),
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct TextOperation {
    pub components: Vec<TextComponent>,
}

impl TextOperation {
    pub fn new() -> Self {
        Self {
            components: Vec::new(),
        }
    }

    pub fn retain(&mut self, n: usize) -> &mut Self {
        if n == 0 {
            return self;
        }
        if let Some(TextComponent::Retain(last)) = self.components.last_mut() {
            *last = last.saturating_add(n);
        } else {
            self.components.push(TextComponent::Retain(n));
        }
        self
    }

    pub fn insert(&mut self, text: impl Into<String>) -> &mut Self {
        let text = text.into();
        if text.is_empty() {
            return self;
        }
        match self.components.last_mut() {
            Some(TextComponent::Insert(last)) => last.push_str(&text),
            Some(TextComponent::Delete(_)) => {
                let len = self.components.len();
                if len >= 2
                    && let TextComponent::Insert(prev) = &mut self.components[len - 2]
                {
                    prev.push_str(&text);
                    return self;
                }
                self.components.insert(len - 1, TextComponent::Insert(text));
            }
            _ => self.components.push(TextComponent::Insert(text)),
        }
        self
    }

    pub fn delete(&mut self, n: usize) -> &mut Self {
        if n == 0 {
            return self;
        }
        if let Some(TextComponent::Delete(last)) = self.components.last_mut() {
            *last = last.saturating_add(n);
        } else {
            self.components.push(TextComponent::Delete(n));
        }
        self
    }

    pub fn normalize(&self) -> Self {
        let mut out = Self::new();
        for component in &self.components {
            match component {
                TextComponent::Retain(n) => {
                    out.retain(*n);
                }
                TextComponent::Insert(s) => {
                    out.insert(s.clone());
                }
                TextComponent::Delete(n) => {
                    out.delete(*n);
                }
            }
        }
        out
    }

    pub fn base_len(&self) -> usize {
        self.components
            .iter()
            .map(|c| match c {
                TextComponent::Retain(n) | TextComponent::Delete(n) => *n,
                TextComponent::Insert(_) => 0,
            })
            .fold(0, usize::saturating_add)
    }

    pub fn apply(&self, doc: &str) -> Result<String> {
        let chars: Vec<char> = doc.chars().collect();
        let expected = self.base_len();
        if expected != chars.len() {
            return Err(Error::new(
                format!(
                    "operation base length ({expected}) does not match document length ({})",
                    chars.len()
                ),
                ErrorType::BadRequest,
            )
            .into());
        }

        let mut result = String::with_capacity(doc.len());
        let mut index = 0usize;
        for component in &self.components {
            match component {
                TextComponent::Retain(n) => {
                    for ch in &chars[index..index + *n] {
                        result.push(*ch);
                    }
                    index += *n;
                }
                TextComponent::Insert(s) => {
                    result.push_str(s);
                }
                TextComponent::Delete(n) => {
                    index += *n;
                }
            }
        }
        Ok(result)
    }
}

/// Transforms two concurrent operations `a` and `b` against the same base document
/// so that `apply(apply(doc, a), b_prime) == apply(apply(doc, b), a_prime)`.
pub fn transform_ops(
    a: &TextOperation,
    b: &TextOperation,
    a_has_priority: bool,
) -> Result<(TextOperation, TextOperation)> {
    if a.base_len() != b.base_len() {
        return Err(Error::new(
            format!(
                "cannot transform operations with mismatched base lengths ({} vs {})",
                a.base_len(),
                b.base_len()
            ),
            ErrorType::BadRequest,
        )
        .into());
    }

    let a_norm = a.normalize();
    let b_norm = b.normalize();

    let mut a_prime = TextOperation::new();
    let mut b_prime = TextOperation::new();

    let mut ia = 0usize;
    let mut ib = 0usize;
    let mut cur_a = a_norm.components.get(ia).cloned();
    let mut cur_b = b_norm.components.get(ib).cloned();

    while cur_a.is_some() || cur_b.is_some() {
        if let Some(TextComponent::Insert(ref text_a)) = cur_a
            && (a_has_priority || !matches!(cur_b, Some(TextComponent::Insert(_))))
        {
            a_prime.insert(text_a.clone());
            b_prime.retain(text_a.chars().count());
            ia += 1;
            cur_a = a_norm.components.get(ia).cloned();
            continue;
        }
        if let Some(TextComponent::Insert(ref text_b)) = cur_b {
            a_prime.retain(text_b.chars().count());
            b_prime.insert(text_b.clone());
            ib += 1;
            cur_b = b_norm.components.get(ib).cloned();
            continue;
        }

        match (cur_a.clone(), cur_b.clone()) {
            (Some(TextComponent::Retain(na)), Some(TextComponent::Retain(nb))) => {
                let min_n = na.min(nb);
                a_prime.retain(min_n);
                b_prime.retain(min_n);
                if na > nb {
                    cur_a = Some(TextComponent::Retain(na - nb));
                    ib += 1;
                    cur_b = b_norm.components.get(ib).cloned();
                } else if nb > na {
                    ia += 1;
                    cur_a = a_norm.components.get(ia).cloned();
                    cur_b = Some(TextComponent::Retain(nb - na));
                } else {
                    ia += 1;
                    ib += 1;
                    cur_a = a_norm.components.get(ia).cloned();
                    cur_b = b_norm.components.get(ib).cloned();
                }
            }
            (Some(TextComponent::Delete(na)), Some(TextComponent::Delete(nb))) => {
                if na > nb {
                    cur_a = Some(TextComponent::Delete(na - nb));
                    ib += 1;
                    cur_b = b_norm.components.get(ib).cloned();
                } else if nb > na {
                    ia += 1;
                    cur_a = a_norm.components.get(ia).cloned();
                    cur_b = Some(TextComponent::Delete(nb - na));
                } else {
                    ia += 1;
                    ib += 1;
                    cur_a = a_norm.components.get(ia).cloned();
                    cur_b = b_norm.components.get(ib).cloned();
                }
            }
            (Some(TextComponent::Delete(na)), Some(TextComponent::Retain(nb))) => {
                let min_n = na.min(nb);
                a_prime.delete(min_n);
                if na > nb {
                    cur_a = Some(TextComponent::Delete(na - nb));
                    ib += 1;
                    cur_b = b_norm.components.get(ib).cloned();
                } else if nb > na {
                    ia += 1;
                    cur_a = a_norm.components.get(ia).cloned();
                    cur_b = Some(TextComponent::Retain(nb - na));
                } else {
                    ia += 1;
                    ib += 1;
                    cur_a = a_norm.components.get(ia).cloned();
                    cur_b = b_norm.components.get(ib).cloned();
                }
            }
            (Some(TextComponent::Retain(na)), Some(TextComponent::Delete(nb))) => {
                let min_n = na.min(nb);
                b_prime.delete(min_n);
                if na > nb {
                    cur_a = Some(TextComponent::Retain(na - nb));
                    ib += 1;
                    cur_b = b_norm.components.get(ib).cloned();
                } else if nb > na {
                    ia += 1;
                    cur_a = a_norm.components.get(ia).cloned();
                    cur_b = Some(TextComponent::Delete(nb - na));
                } else {
                    ia += 1;
                    ib += 1;
                    cur_a = a_norm.components.get(ia).cloned();
                    cur_b = b_norm.components.get(ib).cloned();
                }
            }
            _ => {
                return Err(Error::new(
                    "unbalanced operation lengths during OT transform",
                    ErrorType::BadRequest,
                )
                .into());
            }
        }
    }

    Ok((a_prime, b_prime))
}

pub fn transform_cursor(position: usize, op: &TextOperation) -> usize {
    let mut new_pos = position;
    let mut index = 0usize;
    for component in &op.components {
        match component {
            TextComponent::Retain(n) => {
                index += *n;
            }
            TextComponent::Insert(s) => {
                if index <= position {
                    new_pos += s.chars().count();
                }
            }
            TextComponent::Delete(n) => {
                if index < position {
                    let removed = (*n).min(position - index);
                    new_pos = new_pos.saturating_sub(removed);
                }
                index += *n;
            }
        }
    }
    new_pos
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_tp1(doc: &str, a: &TextOperation, b: &TextOperation) {
        let (a_prime, b_prime) =
            transform_ops(a, b, true).expect("transform should succeed");
        let doc_a = a.apply(doc).expect("apply a");
        let doc_b = b.apply(doc).expect("apply b");
        let doc_ab = b_prime.apply(&doc_a).expect("apply b_prime after a");
        let doc_ba = a_prime.apply(&doc_b).expect("apply a_prime after b");
        assert_eq!(doc_ab, doc_ba, "OT TP1 convergence failed");
    }

    #[test]
    fn concurrent_inserts_at_same_offset_converge() {
        let doc = "hello world";
        let mut a = TextOperation::new();
        a.retain(6).insert("dear ").retain(5);
        let mut b = TextOperation::new();
        b.retain(6).insert("brave ").retain(5);

        assert_tp1(doc, &a, &b);
    }

    #[test]
    fn overlapping_deletes_and_unicode_inserts_converge() {
        let doc = "alpha beta gamma";
        let mut a = TextOperation::new();
        a.retain(6).delete(5).insert("مرحبا ").retain(5);
        let mut b = TextOperation::new();
        b.retain(4).delete(6).insert("★").retain(6);

        assert_tp1(doc, &a, &b);
    }

    #[test]
    fn cursor_shifts_across_insert_and_delete() {
        let mut op = TextOperation::new();
        op.retain(2).insert("XYZ").delete(2).retain(4);
        assert_eq!(transform_cursor(1, &op), 1);
        assert_eq!(transform_cursor(3, &op), 5);
        assert_eq!(transform_cursor(6, &op), 7);
    }

    #[test]
    fn building_an_operation_merges_neighbours_and_skips_empty_parts() {
        let mut op = TextOperation::new();
        op.retain(0).insert("").delete(0);
        assert_eq!(op, TextOperation::default());

        op.insert("a").insert("b").delete(1).insert("c").delete(2);
        let expected = [
            TextComponent::Insert("abc".into()),
            TextComponent::Delete(3),
        ];
        assert_eq!(op.components, expected);
        assert_eq!(op.base_len(), 3);
        assert_eq!(op.apply("xyz").unwrap(), "abc");
    }

    #[test]
    fn every_pair_of_concurrent_edits_converges() {
        use TextComponent::{Delete, Insert, Retain};
        let operations = [
            vec![Retain(6)],
            vec![Delete(6)],
            vec![Retain(2), Delete(4)],
            vec![Delete(2), Retain(4)],
            vec![Delete(4), Insert("X".into()), Retain(2)],
            vec![Insert("é".into()), Retain(6)],
            vec![Retain(3), Insert("★★".into()), Delete(3)],
            vec![Retain(1), Delete(1), Retain(4), Insert("end".into())],
        ]
        .map(|components| TextOperation { components });
        for a in &operations {
            for b in &operations {
                assert_tp1("abcdef", a, b);
            }
        }
    }

    #[test]
    fn the_priority_decides_whose_insert_comes_first() {
        let mut a = TextOperation::new();
        a.insert("A").retain(1);
        let mut b = TextOperation::new();
        b.insert("B").retain(1);
        for (a_has_priority, expected) in [(true, "AB-"), (false, "BA-")] {
            let (a_prime, _) = transform_ops(&a, &b, a_has_priority).unwrap();
            assert_eq!(a_prime.apply("B-").unwrap(), expected);
        }
    }

    #[test]
    fn operations_of_another_length_are_refused() {
        let mut op = TextOperation::new();
        op.retain(3);
        let mut longer = TextOperation::new();
        longer.retain(4);
        let applied = op.apply("four").unwrap_err();
        assert_eq!(applied.error_type, ErrorType::BadRequest);
        assert!(
            applied
                .message
                .contains("(3) does not match document length (4)")
        );
        let transformed = transform_ops(&op, &longer, true).unwrap_err();
        assert_eq!(transformed.error_type, ErrorType::BadRequest);
        assert!(transformed.message.contains("(3 vs 4)"));
    }

    #[test]
    fn lengths_that_overflow_are_refused_instead_of_wrapping() {
        let mut wrapping = TextOperation::new();
        wrapping.delete(usize::MAX).retain(4);
        let applied = wrapping.apply("abc").unwrap_err();
        assert_eq!(applied.error_type, ErrorType::BadRequest);

        let mut longest = TextOperation::new();
        longest.delete(usize::MAX).delete(1);
        assert_eq!(longest.components, [TextComponent::Delete(usize::MAX)]);
        let transformed = transform_ops(&wrapping, &longest, true).unwrap_err();
        assert_eq!(transformed.error_type, ErrorType::BadRequest);
        assert!(transformed.message.contains("unbalanced"));
    }
}
