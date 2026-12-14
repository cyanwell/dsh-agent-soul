use uniffi_bindgen::ComponentInterface;
use uniffi_bindgen::interface::{AsType, Enum, FfiType, Type, Variant};

use super::ir::ApiIr;
use super::support::{
    converter_suffix, member_name, native_member_name, public_type_name, public_variant_name,
    render_public_type,
};
use crate::bindings::templates;

pub(crate) struct ApiTypeConverterRenderer<'a> {
    ci: &'a ComponentInterface,
    api_ir: &'a ApiIr,
}

impl<'a> ApiTypeConverterRenderer<'a> {
    pub(crate) fn new(ci: &'a ComponentInterface, api_ir: &'a ApiIr) -> Self {
        Self { ci, api_ir }
    }

    pub(crate) fn render_ets(&self) -> String {
        if !self.api_ir.has_rustbuffer_values() {
            return String::new();
        }
        let records = self.render_record_converters();
        let tagged_enums = self.render_tagged_enum_converters();
        let errors = self.render_error_converters();
        let buffers = self.render_buffer_converters();

        templates::join_blocks([records, tagged_enums, errors, buffers])
    }

    pub(crate) fn render_lowered_argument(
        ci: &ComponentInterface,
        name: &str,
        type_: &Type,
    ) -> String {
        let name = member_name(name);
        if let Type::Object {
            name: type_name,
            imp,
            ..
        } = type_
        {
            if imp.has_callback_interface() {
                return format!("__arktsLower{}({name})", public_type_name(type_name));
            }
            if let Some(object) = ci.get_object_definition(type_name) {
                let clone_symbol = native_member_name(object.ffi_object_clone().name());
                return format!(
                    "native.{clone_symbol}(({name} as object as {{ uniffiHandle: () => bigint }}).uniffiHandle())"
                );
            }
            return format!("__arktsClone{}({name})", public_type_name(type_name));
        }
        if matches!(type_, Type::CallbackInterface { .. }) {
            return format!("__arktsLower{}({name})", converter_suffix(type_));
        }
        match FfiType::from(type_) {
            FfiType::RustBuffer(_) => format!("__arktsLower{}({name})", converter_suffix(type_)),
            FfiType::ForeignBytes => name,
            FfiType::Handle | FfiType::UInt64 | FfiType::Int64 => name,
            FfiType::Int8 => match type_ {
                Type::Boolean => format!("{name} ? 1 : 0"),
                _ => name,
            },
            _ => name,
        }
    }

    pub(crate) fn render_lifted_return(
        expr: &str,
        return_type: Option<&Type>,
        force_buffer: bool,
    ) -> String {
        match return_type {
            Some(type_) if force_buffer => {
                format!(
                    "__arktsLift{}({expr}) as {}",
                    converter_suffix(type_),
                    render_public_type(type_)
                )
            }
            Some(type_) if matches!(FfiType::from(type_), FfiType::RustBuffer(_)) => {
                format!(
                    "__arktsLift{}({expr}) as {}",
                    converter_suffix(type_),
                    render_public_type(type_)
                )
            }
            Some(Type::UInt64 | Type::Int64) => format!("BigInt({expr})"),
            Some(Type::Object { name, imp, .. }) if imp.has_callback_interface() => {
                format!(
                    "__arktsLift{}(BigInt({expr})) as {}",
                    public_type_name(name),
                    public_type_name(name)
                )
            }
            Some(Type::Object { name, .. }) => {
                format!("{}.fromHandle(BigInt({expr}))", public_type_name(name))
            }
            Some(Type::Boolean) => format!("{expr} !== 0"),
            _ => expr.to_string(),
        }
    }

    fn render_record_converters(&self) -> String {
        templates::join_blocks(self.ci.record_definitions().iter().map(|record| {
            let suffix = public_type_name(record.name());
            let type_name = public_type_name(record.name());
            let writes = record
                .fields()
                .iter()
                .map(|field| {
                    self.render_write_statement(
                        &field.as_type(),
                        &format!("value.{}", member_name(field.name())),
                    )
                })
                .collect();
            let reads = record
                .fields()
                .iter()
                .map(|field| templates::ApiConverterRead {
                    name: member_name(field.name()),
                    expr: self.render_read_expression(&field.as_type()),
                })
                .collect();
            templates::api_record_converter(
                suffix,
                type_name,
                record_has_value_api(record),
                writes,
                reads,
            )
        }))
    }

    fn render_tagged_enum_converters(&self) -> String {
        templates::join_blocks(
            self.ci
                .enum_definitions()
                .iter()
                .filter(|enum_def| {
                    !enum_def.is_flat() && !self.ci.is_name_used_as_error(enum_def.name())
                })
                .map(|enum_def| self.render_tagged_enum_converter_ets(enum_def)),
        )
    }

    fn render_error_converters(&self) -> String {
        templates::join_blocks(
            self.ci
                .enum_definitions()
                .iter()
                .filter(|enum_def| self.ci.is_name_used_as_error(enum_def.name()))
                .map(|enum_def| self.render_error_converter_ets(enum_def)),
        )
    }

    fn render_buffer_converters(&self) -> String {
        templates::join_blocks(self.api_ir.buffer_types().iter().map(|type_| {
            if self.ci.is_external(type_) {
                return String::new();
            }
            let suffix = converter_suffix(type_);
            let public_type = render_public_type(type_);
            let (direct_lower_expression, direct_lift_expression) = if matches!(type_, Type::String)
            {
                (
                    "FfiConverterString.lower(value)".to_string(),
                    "FfiConverterString.lift(bytes)".to_string(),
                )
            } else {
                (String::new(), String::new())
            };
            templates::api_buffer_converter(
                suffix,
                public_type,
                self.render_write_statement(type_, "value"),
                self.render_read_expression(type_),
                direct_lower_expression,
                direct_lift_expression,
                self.buffer_converter_emits_read_write(type_),
            )
        }))
    }

    fn buffer_converter_emits_read_write(&self, type_: &Type) -> bool {
        match type_ {
            Type::Enum { name, .. } => !self.is_error_enum(name) && !self.is_tagged_enum(name),
            Type::Custom { .. } => matches!(FfiType::from(type_), FfiType::RustBuffer(_)),
            _ => false,
        }
    }

    fn render_tagged_enum_converter_ets(&self, enum_def: &Enum) -> String {
        let type_name = public_type_name(enum_def.name());
        let write_cases = enum_def
            .variants()
            .iter()
            .enumerate()
            .map(|(index, variant)| {
                let writes = variant
                    .fields()
                    .iter()
                    .enumerate()
                    .map(|(field_index, field)| {
                        self.render_write_statement(
                            &field.as_type(),
                            &format!("value.{}", variant_field_name(field.name(), field_index)),
                        )
                    })
                    .collect();
                templates::ApiTaggedEnumWriteCase {
                    tag: public_variant_name(variant.name()),
                    discriminant: render_variant_discriminant(enum_def, index),
                    writes,
                }
            })
            .collect();
        let read_cases = enum_def
            .variants()
            .iter()
            .enumerate()
            .map(|(index, variant)| templates::ApiTaggedEnumReadCase {
                discriminant: render_variant_discriminant(enum_def, index),
                fields: self.render_variant_read_fields(variant),
            })
            .collect();
        templates::api_tagged_enum_converter(type_name, write_cases, read_cases)
    }

    fn render_error_converter_ets(&self, enum_def: &Enum) -> String {
        let type_name = public_type_name(enum_def.name());
        let write_cases = enum_def
            .variants()
            .iter()
            .enumerate()
            .map(|(index, variant)| {
                let writes = variant
                    .fields()
                    .iter()
                    .enumerate()
                    .map(|(field_index, field)| {
                        self.render_write_statement(
                            &field.as_type(),
                            &format!("payload.{}", variant_field_name(field.name(), field_index)),
                        )
                    })
                    .collect();
                templates::ApiErrorWriteCase {
                    tag: public_variant_name(variant.name()),
                    discriminant: render_variant_discriminant(enum_def, index),
                    payload_class: format!(
                        "{}{}Payload",
                        type_name,
                        public_variant_name(variant.name())
                    ),
                    writes,
                }
            })
            .collect();
        let read_cases = enum_def
            .variants()
            .iter()
            .enumerate()
            .map(|(index, variant)| templates::ApiErrorReadCase {
                discriminant: render_variant_discriminant(enum_def, index),
                factory: member_name(variant.name()),
                fields: variant
                    .fields()
                    .iter()
                    .map(|field| self.render_read_expression(&field.as_type()))
                    .collect::<Vec<_>>()
                    .join(", "),
            })
            .collect();
        templates::api_error_converter(type_name, write_cases, read_cases)
    }

    fn render_variant_read_fields(&self, variant: &Variant) -> String {
        let mut fields = vec![format!("tag: '{}'", public_variant_name(variant.name()))];
        for (field_index, field) in variant.fields().iter().enumerate() {
            fields.push(format!(
                "{}: {}",
                variant_field_name(field.name(), field_index),
                self.render_read_expression(&field.as_type())
            ));
        }
        fields.join(", ")
    }

    fn render_write_statement(&self, type_: &Type, value: &str) -> String {
        if self.ci.is_external(type_) && matches!(FfiType::from(type_), FfiType::RustBuffer(_)) {
            return format!("__arktsWrite{}(writer, {value});", converter_suffix(type_));
        }
        match type_ {
            Type::UInt8 => format!("writer.writeU8({value});"),
            Type::Int8 => format!("writer.writeI8({value});"),
            Type::UInt16 => format!("writer.writeU16({value});"),
            Type::Int16 => format!("writer.writeI16({value});"),
            Type::UInt32 => format!("writer.writeU32({value});"),
            Type::Int32 => format!("writer.writeI32({value});"),
            Type::Float32 => format!("writer.writeF32({value});"),
            Type::Float64 => format!("writer.writeF64({value});"),
            Type::Duration => format!("writeUniffiDuration(writer, {value});"),
            Type::Boolean => format!("writer.writeI8({value} ? 1 : 0);"),
            Type::String => {
                format!("writer.writeLengthPrefixedBytes(FfiConverterString.lower({value}));")
            }
            Type::Bytes => format!("writer.writeLengthPrefixedBytes({value});"),
            Type::Timestamp => format!("writeUniffiTimestamp(writer, {value});"),
            Type::UInt64 | Type::Int64 => format!("writer.writeI64({value});"),
            Type::Optional { inner_type } => format!(
                "if ({value} === undefined) {{ writer.writeI8(0); }} else {{ writer.writeI8(1); {} }}",
                self.render_write_statement(inner_type, value)
            ),
            Type::Box { inner_type } => self.render_write_statement(inner_type, value),
            Type::Sequence { inner_type } | Type::Set { inner_type } => format!(
                "writer.writeI32({value}.length); for (const item of {value}) {{ {} }}",
                self.render_write_statement(inner_type, "item")
            ),
            Type::Map {
                key_type,
                value_type,
            } => format!(
                "writer.writeI32({value}.size); for (const [key, item] of {value}) {{ {} {} }}",
                self.render_write_statement(key_type, "key"),
                self.render_write_statement(value_type, "item")
            ),
            Type::Record { name, .. } => {
                format!("__arktsWrite{}(writer, {value});", public_type_name(name))
            }
            Type::Enum { name, .. } if self.is_error_enum(name) => {
                format!("__arktsWrite{}(writer, {value});", public_type_name(name))
            }
            Type::Enum { name, .. } if self.is_tagged_enum(name) => {
                format!("__arktsWrite{}(writer, {value});", public_type_name(name))
            }
            Type::Enum { .. } => format!("writer.writeI32({value} as number);"),
            Type::Object { name, imp, .. } if imp.has_callback_interface() => {
                format!(
                    "writer.writeI64(__arktsLower{}({value}));",
                    public_type_name(name)
                )
            }
            Type::Object { name, .. } => {
                if let Some(object) = self.ci.get_object_definition(name) {
                    let clone_symbol = native_member_name(object.ffi_object_clone().name());
                    format!(
                        "writer.writeI64(native.{clone_symbol}(({value} as object as {{ uniffiHandle: () => bigint }}).uniffiHandle()));"
                    )
                } else {
                    format!(
                        "writer.writeI64(__arktsClone{}({value}));",
                        public_type_name(name)
                    )
                }
            }
            Type::CallbackInterface { .. } => {
                format!(
                    "writer.writeI64(__arktsLower{}({value}));",
                    converter_suffix(type_)
                )
            }
            Type::Custom { builtin, .. } => self.render_write_statement(builtin, value),
        }
    }

    fn render_read_expression(&self, type_: &Type) -> String {
        if self.ci.is_external(type_) && matches!(FfiType::from(type_), FfiType::RustBuffer(_)) {
            return format!("__arktsRead{}(reader)", converter_suffix(type_));
        }
        match type_ {
            Type::UInt8 => "reader.readU8()".to_string(),
            Type::Int8 => "reader.readI8()".to_string(),
            Type::UInt16 => "reader.readU16()".to_string(),
            Type::Int16 => "reader.readI16()".to_string(),
            Type::UInt32 => "reader.readU32()".to_string(),
            Type::Int32 => "reader.readI32()".to_string(),
            Type::Float32 => "reader.readF32()".to_string(),
            Type::Float64 => "reader.readF64()".to_string(),
            Type::Duration => "readUniffiDuration(reader)".to_string(),
            Type::Boolean => "reader.readI8() !== 0".to_string(),
            Type::String => "FfiConverterString.lift(reader.readLengthPrefixedBytes())".to_string(),
            Type::Bytes => "reader.readLengthPrefixedBytes()".to_string(),
            Type::Timestamp => "readUniffiTimestamp(reader)".to_string(),
            Type::UInt64 | Type::Int64 => "reader.readI64()".to_string(),
            Type::Optional { inner_type } => format!(
                "(reader.readI8() === 0 ? undefined : {})",
                self.render_read_expression(inner_type)
            ),
            Type::Box { inner_type } => self.render_read_expression(inner_type),
            Type::Sequence { inner_type } | Type::Set { inner_type } => format!(
                "Array.from({{ length: reader.readI32() }}, () => {})",
                self.render_read_expression(inner_type)
            ),
            Type::Map {
                key_type,
                value_type,
            } => format!(
                "new Map(Array.from({{ length: reader.readI32() }}, () => [{} as {}, {} as {}]))",
                self.render_read_expression(key_type),
                render_public_type(key_type),
                self.render_read_expression(value_type),
                render_public_type(value_type)
            ),
            Type::Record { name, .. } => format!("__arktsRead{}(reader)", public_type_name(name)),
            Type::Enum { name, .. } if self.is_error_enum(name) => {
                format!("__arktsRead{}(reader)", public_type_name(name))
            }
            Type::Enum { name, .. } if self.is_tagged_enum(name) => {
                format!("__arktsRead{}(reader)", public_type_name(name))
            }
            Type::Enum { name, .. } => format!("reader.readI32() as {}", public_type_name(name)),
            Type::Object { name, imp, .. } if imp.has_callback_interface() => {
                format!(
                    "__arktsLift{}(BigInt(reader.readI64()))",
                    public_type_name(name)
                )
            }
            Type::Object { name, .. } => format!(
                "{}.fromHandle(BigInt(reader.readI64()))",
                public_type_name(name)
            ),
            Type::CallbackInterface { name, .. } => {
                format!("reader.readI64() as unknown as {}", public_type_name(name))
            }
            Type::Custom { builtin, .. } => self.render_read_expression(builtin),
        }
    }

    fn is_tagged_enum(&self, name: &str) -> bool {
        self.ci
            .enum_definitions()
            .iter()
            .find(|enum_def| enum_def.name() == name)
            .is_some_and(|enum_def| {
                !enum_def.is_flat() && !self.ci.is_name_used_as_error(enum_def.name())
            })
    }

    fn is_error_enum(&self, name: &str) -> bool {
        self.ci.is_name_used_as_error(name)
    }
}

fn render_variant_discriminant(enum_def: &Enum, index: usize) -> String {
    let _ = enum_def;
    (index + 1).to_string()
}

fn variant_field_name(name: &str, index: usize) -> String {
    if name.is_empty() {
        format!("value{index}")
    } else {
        member_name(name)
    }
}

fn record_has_value_api(record: &uniffi_bindgen::interface::Record) -> bool {
    !record.constructors().is_empty() || !record.methods().is_empty()
}
