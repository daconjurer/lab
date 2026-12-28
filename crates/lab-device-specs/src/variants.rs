//! Fieldless enums that list their variants, such as a device's kinds of command or its error codes: [`Variants`], and
//! [`variants!`](macro@crate::variants), which declares one so the list cannot miss a variant.
//!
//! Rust cannot list an enum's variants by itself; a list written by hand next to the enum would miss the next variant
//! added, and a parser walking it would never recognise that command or error.

/// A fieldless enum that lists its variants; [`variants!`](macro@crate::variants) declares one, so the list cannot miss
/// a variant.
pub trait Variants: Sized + 'static {
    /// Every variant, in the order declared.
    const ALL: &'static [Self];
}

/// Declares a fieldless enum, deriving `Debug`, `Clone`, `Copy`, `PartialEq` and `Eq`, and lists its variants in
/// [`Variants::ALL`](crate::variants::Variants::ALL); every variant ends with a comma, the last included.
#[macro_export]
macro_rules! variants {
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

        impl $crate::variants::Variants for $name {
            const ALL: &'static [Self] = &[$(Self::$variant,)*];
        }
    };
    ($($tokens:tt)*) => {
        compile_error!("variants! takes a fieldless enum whose every variant ends with a comma, the last included");
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    variants! {
        /// Two variants.
        enum Toy {
            /// A variant with its own doc comment.
            First,
            Second,
        }
    }

    #[test]
    fn all_lists_every_variant_in_order() {
        assert_eq!(Toy::ALL, [Toy::First, Toy::Second]);
    }
}
