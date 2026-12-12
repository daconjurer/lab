//! A device's kinds of command as a fieldless enum that lists its variants, whatever its protocol: [`Variants`], and
//! [`kinds!`](crate::kinds), which declares one so the list cannot miss a variant.
//!
//! Rust cannot list an enum's variants by itself; a list written by hand next to the enum would miss the next variant
//! added, and a parser walking it would never recognise that command.

/// A fieldless enum that lists its variants; [`kinds!`](crate::kinds) declares one, so the list cannot miss a variant.
pub trait Variants: Sized + 'static {
    /// Every variant, in the order declared.
    const ALL: &'static [Self];
}

/// Declares a fieldless enum of a device's kinds of command, deriving `Debug`, `Clone`, `Copy`, `PartialEq` and `Eq`,
/// and lists its variants in [`Variants::ALL`](crate::kind::Variants::ALL); every variant ends with a comma, the last
/// included.
#[macro_export]
macro_rules! kinds {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $($(#[$variant_meta:meta])* $variant:ident,)*
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        $vis enum $name {
            $($(#[$variant_meta])* $variant,)*
        }

        impl $crate::kind::Variants for $name {
            const ALL: &'static [Self] = &[$(Self::$variant,)*];
        }
    };
    ($($tokens:tt)*) => {
        compile_error!("kinds! takes a fieldless enum whose every variant ends with a comma, the last included");
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    kinds! {
        /// Two kinds.
        enum Toy {
            /// A variant with its own doc comment.
            First,
            Second,
        }
    }

    #[test]
    fn kinds_lists_every_variant_in_order() {
        assert_eq!(Toy::ALL, [Toy::First, Toy::Second]);
    }
}
