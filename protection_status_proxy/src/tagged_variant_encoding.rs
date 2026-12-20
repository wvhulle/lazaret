use std::{
    collections::HashMap,
    ffi::OsString,
    fmt,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};

use zbus::{OwnedVariant, Structure, Variant};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VariantDecodingError {
    NotTaggedVariant {
        enum_name: &'static str,
    },
    MissingField {
        enum_name: &'static str,
        field_name: &'static str,
    },
    WrongFieldType {
        enum_name: &'static str,
        field_name: &'static str,
    },
}

impl fmt::Display for VariantDecodingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotTaggedVariant { enum_name } => write!(
                formatter,
                "a {enum_name} is not a (variant name, fields) structure"
            ),
            Self::MissingField {
                enum_name,
                field_name,
            } => write!(formatter, "a {enum_name} lacks its field {field_name}"),
            Self::WrongFieldType {
                enum_name,
                field_name,
            } => write!(
                formatter,
                "the field {field_name} of a {enum_name} has the wrong type"
            ),
        }
    }
}

impl std::error::Error for VariantDecodingError {}

#[derive(Default)]
pub(crate) struct EncodedFields {
    field_values: HashMap<String, Variant<'static>>,
}

impl EncodedFields {
    pub(crate) fn with(
        mut self,
        field_name: &'static str,
        field_value: impl Into<Variant<'static>>,
    ) -> Self {
        self.field_values
            .insert(field_name.to_owned(), field_value.into());
        self
    }

    pub(crate) fn with_path(self, field_name: &'static str, field_path: &Path) -> Self {
        self.with(field_name, field_path.as_os_str().as_bytes().to_vec())
    }
}

pub(crate) struct DecodedFields {
    enum_name: &'static str,
    field_values: HashMap<String, OwnedVariant>,
}

impl DecodedFields {
    fn taken_variant(
        &mut self,
        field_name: &'static str,
    ) -> Result<OwnedVariant, VariantDecodingError> {
        self.field_values
            .remove(field_name)
            .ok_or(VariantDecodingError::MissingField {
                enum_name: self.enum_name,
                field_name,
            })
    }

    const fn wrong_type(&self, field_name: &'static str) -> VariantDecodingError {
        VariantDecodingError::WrongFieldType {
            enum_name: self.enum_name,
            field_name,
        }
    }

    pub(crate) fn take<FieldValue>(
        &mut self,
        field_name: &'static str,
    ) -> Result<FieldValue, VariantDecodingError>
    where
        FieldValue: TryFrom<OwnedVariant>,
    {
        let field_variant = self.taken_variant(field_name)?;
        FieldValue::try_from(field_variant).map_err(|_wrong_type| self.wrong_type(field_name))
    }

    pub(crate) fn take_path(
        &mut self,
        field_name: &'static str,
    ) -> Result<PathBuf, VariantDecodingError> {
        let path_bytes: Vec<u8> = self.take(field_name)?;
        Ok(PathBuf::from(OsString::from_vec(path_bytes)))
    }

    pub(crate) fn take_tagged<Nested: TaggedVariantEncoding>(
        &mut self,
        field_name: &'static str,
    ) -> Result<Nested, VariantDecodingError> {
        Nested::from_tagged_variant(self.taken_variant(field_name)?)
    }

    pub(crate) fn take_tagged_list<Nested: TaggedVariantEncoding>(
        &mut self,
        field_name: &'static str,
    ) -> Result<Vec<Nested>, VariantDecodingError> {
        let listed_variants: Vec<OwnedVariant> = self.take(field_name)?;
        listed_variants
            .into_iter()
            .map(Nested::from_tagged_variant)
            .collect()
    }
}

pub(crate) trait TaggedVariantEncoding: Sized {
    const ENUM_NAME: &'static str;

    fn variant_name(&self) -> &'static str;

    fn encoded_fields(&self) -> EncodedFields;

    fn decoded_from(
        variant_name: &str,
        decoded_fields: DecodedFields,
    ) -> Result<Self, VariantDecodingError>;

    fn tagged_structure(&self) -> Structure<'static> {
        Structure::from((
            self.variant_name().to_owned(),
            self.encoded_fields().field_values,
        ))
    }

    fn from_tagged_parts(
        variant_name: &str,
        field_values: HashMap<String, OwnedVariant>,
    ) -> Result<Self, VariantDecodingError> {
        Self::decoded_from(
            variant_name,
            DecodedFields {
                enum_name: Self::ENUM_NAME,
                field_values,
            },
        )
    }

    fn from_tagged_variant(tagged_variant: OwnedVariant) -> Result<Self, VariantDecodingError> {
        let (variant_name, field_values) = <(String, HashMap<String, OwnedVariant>)>::try_from(
            tagged_variant,
        )
        .map_err(|_not_tagged| VariantDecodingError::NotTaggedVariant {
            enum_name: Self::ENUM_NAME,
        })?;
        Self::from_tagged_parts(&variant_name, field_values)
    }
}

macro_rules! tagged_variant_wire_format {
    ($tagged:ty) => {
        impl ::zbus::Type for $tagged {
            const SIGNATURE: &'static ::zbus::Signature = <(
                String,
                ::std::collections::HashMap<String, ::zbus::OwnedVariant>,
            ) as ::zbus::Type>::SIGNATURE;
        }

        impl ::serde::Serialize for $tagged {
            fn serialize<WireSerializer: ::serde::Serializer>(
                &self,
                wire_serializer: WireSerializer,
            ) -> Result<WireSerializer::Ok, WireSerializer::Error> {
                use $crate::tagged_variant_encoding::TaggedVariantEncoding;
                ::serde::Serialize::serialize(&self.tagged_structure(), wire_serializer)
            }
        }

        impl<'de> ::serde::Deserialize<'de> for $tagged {
            fn deserialize<WireDeserializer: ::serde::Deserializer<'de>>(
                wire_deserializer: WireDeserializer,
            ) -> Result<Self, WireDeserializer::Error> {
                use $crate::tagged_variant_encoding::TaggedVariantEncoding;
                let (variant_name, field_values): (
                    String,
                    ::std::collections::HashMap<String, ::zbus::OwnedVariant>,
                ) = ::serde::Deserialize::deserialize(wire_deserializer)?;
                Self::from_tagged_parts(&variant_name, field_values)
                    .map_err(::serde::de::Error::custom)
            }
        }

        impl From<$tagged> for ::zbus::Variant<'static> {
            fn from(tagged_value: $tagged) -> Self {
                use $crate::tagged_variant_encoding::TaggedVariantEncoding;
                ::zbus::Variant::Structure(tagged_value.tagged_structure())
            }
        }

        impl From<&$tagged> for ::zbus::Variant<'static> {
            fn from(tagged_value: &$tagged) -> Self {
                use $crate::tagged_variant_encoding::TaggedVariantEncoding;
                ::zbus::Variant::Structure(tagged_value.tagged_structure())
            }
        }

        impl TryFrom<::zbus::OwnedVariant> for $tagged {
            type Error = $crate::tagged_variant_encoding::VariantDecodingError;

            fn try_from(tagged_variant: ::zbus::OwnedVariant) -> Result<Self, Self::Error> {
                use $crate::tagged_variant_encoding::TaggedVariantEncoding;
                Self::from_tagged_variant(tagged_variant)
            }
        }
    };
}

pub(crate) use tagged_variant_wire_format;
