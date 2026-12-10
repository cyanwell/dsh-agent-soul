use super::layout::GeneratedPackageLayout;
use super::native_ir::NativeAdapterIr;
use super::native_render::{NativeAdapterRenderer, NativeDtsRenderer};
use super::runtime::{RuntimeFile, render_runtime_files};
use super::spec::ArktsPackageSpec;
use super::{
    api::{
        ir::ApiIr,
        render::ApiTypeConverterRenderer,
        support::{
            converter_suffix, member_name, native_member_name, public_type_name,
            public_variant_name, push_doc, render_public_type, render_return_type,
        },
    },
    ffi_ir::FfiIr,
    templates,
};
use anyhow::Result;
use heck::ToUpperCamelCase;
use std::collections::{BTreeMap, BTreeSet};
use uniffi_bindgen::ComponentInterface;
use uniffi_bindgen::interface::{
    Argument, AsType, Callable, CallbackInterface, Constructor, Enum, FfiType, Method, Object,
    Record, Type, UniffiTraitMethods, Variant,
};

pub(crate) struct RenderedPackage {
    pub(crate) package_json: String,
    pub(crate) component_ets: String,
    pub(crate) component_dts: String,
    pub(crate) native_adapter_rs: String,
    pub(crate) native_dts: String,
    pub(crate) native_has_async: bool,
    pub(crate) native_type_package_json: String,
    pub(crate) runtime_files: Vec<RuntimeFile>,
}

impl RenderedPackage {
    pub(crate) fn render(
        ci: &ComponentInterface,
        spec: &ArktsPackageSpec,
        layout: &GeneratedPackageLayout,
    ) -> Result<Self> {
        let api_ir = ApiIr::from_component(ci);
        let ffi_ir = FfiIr::from_component(ci);
        let native_ir = NativeAdapterIr::from_ffi_ir(&ffi_ir);
        Ok(Self {
            package_json: templates::package_json(spec, layout)?,
            component_ets: ApiComponentRenderer::new(ci, &api_ir, spec, layout).render_ets(),
            component_dts: ApiComponentRenderer::new(ci, &api_ir, spec, layout).render_dts(),
            native_adapter_rs: NativeAdapterRenderer::new(&native_ir).render_rs(),
            native_dts: NativeDtsRenderer::new(&ffi_ir).render(),
            native_has_async: native_ir
                .callables()
                .iter()
                .any(|callable| callable.is_async())
                || native_ir
                    .callback_interfaces()
                    .iter()
                    .any(|callback| callback.methods().iter().any(|method| method.is_async())),
            native_type_package_json: templates::native_type_package_json(
                layout.native_import_path(),
            )?,
            runtime_files: render_runtime_files(&api_ir),
        })
    }
}

struct ApiComponentRenderer<'a> {
    ci: &'a ComponentInterface,
    api_ir: &'a ApiIr,
    spec: &'a ArktsPackageSpec,
    layout: &'a GeneratedPackageLayout,
}

impl<'a> ApiComponentRenderer<'a> {
    fn new(
        ci: &'a ComponentInterface,
        api_ir: &'a ApiIr,
        spec: &'a ArktsPackageSpec,
        layout: &'a GeneratedPackageLayout,
    ) -> Self {
        Self {
            ci,
            api_ir,
            spec,
            layout,
        }
    }

    fn render_ets(&self) -> String {
        templates::api_component_ets(templates::ApiComponentEtsArgs {
            native_import_path: self.layout.native_import_path(),
            external_imports: self.render_external_imports_ets(),
            has_runtime_import: self.api_ir.has_rustbuffer_values(),
            has_temporal_runtime_import: self.api_ir.has_temporal_values(),
            has_typed_error_runtime_import: self.api_ir.has_typed_errors(),
            has_manual_load: self.spec.manual_load,
            custom_types: self.render_custom_types_ets(),
            records: self.render_records_ets(),
            enums: self.render_enums_ets(),
            errors: self.render_errors_ets(),
            type_converters: ApiTypeConverterRenderer::new(self.ci, self.api_ir).render_ets(),
            callback_interfaces: self.render_callback_interfaces_ets(),
            callback_converters: self.render_callback_converters_ets(),
            objects: self.render_objects_ets(),
            functions: self.render_functions_ets(),
        })
    }

    fn render_dts(&self) -> String {
        templates::api_component_dts(
            self.spec.manual_load,
            self.render_external_imports_dts(),
            self.render_custom_types_dts(),
            self.render_records_dts(),
            self.render_enums_dts(),
            self.render_errors_dts(),
            self.render_callback_interfaces_dts(),
            self.render_objects_dts(),
            self.render_functions_dts(),
        )
    }

    fn render_external_imports_ets(&self) -> String {
        render_external_imports(self.ci, self.spec, true)
    }

    fn render_external_imports_dts(&self) -> String {
        render_external_imports(self.ci, self.spec, false)
    }

    fn render_records_ets(&self) -> String {
        templates::join_blocks(self.ci.record_definitions().iter().map(|record| {
            templates::join_blocks([
                if record_has_value_api(record) {
                    render_record_class_ets(self.ci, record)
                } else {
                    templates::api_record(
                        render_doc(record.docstring(), ""),
                        public_type_name(record.name()),
                        render_record_fields(record),
                    )
                },
                render_uniffi_trait_functions_ets(
                    self.ci,
                    record.name(),
                    &record.as_type(),
                    record.uniffi_trait_methods(),
                ),
            ])
        }))
    }

    fn render_custom_types_ets(&self) -> String {
        templates::join_blocks(self.ci.iter_local_types().filter_map(|type_| {
            if let Type::Custom { name, builtin, .. } = type_ {
                Some(templates::api_custom_type(
                    public_type_name(name),
                    render_public_type(builtin),
                ))
            } else {
                None
            }
        }))
    }

    fn render_custom_types_dts(&self) -> String {
        self.render_custom_types_ets()
    }

    fn render_records_dts(&self) -> String {
        templates::join_blocks(self.ci.record_definitions().iter().map(|record| {
            templates::join_blocks([
                if record_has_value_api(record) {
                    render_record_class_dts(record)
                } else {
                    templates::api_record(
                        render_doc(record.docstring(), ""),
                        public_type_name(record.name()),
                        render_record_fields(record),
                    )
                },
                render_uniffi_trait_functions_dts(
                    record.name(),
                    &record.as_type(),
                    record.uniffi_trait_methods(),
                ),
            ])
        }))
    }

    fn render_enums_ets(&self) -> String {
        templates::join_blocks(
            self.ci
                .enum_definitions()
                .iter()
                .filter(|enum_def| !self.ci.is_name_used_as_error(enum_def.name()))
                .map(|enum_def| {
                    templates::join_blocks([
                        if enum_def.is_flat() {
                            render_flat_enum(enum_def)
                        } else {
                            render_tagged_enum(enum_def)
                        },
                        render_enum_associated_functions_ets(self.ci, enum_def),
                        render_uniffi_trait_functions_ets(
                            self.ci,
                            enum_def.name(),
                            &enum_def.as_type(),
                            enum_def.uniffi_trait_methods(),
                        ),
                    ])
                }),
        )
    }

    fn render_enums_dts(&self) -> String {
        templates::join_blocks(
            self.ci
                .enum_definitions()
                .iter()
                .filter(|enum_def| !self.ci.is_name_used_as_error(enum_def.name()))
                .map(|enum_def| {
                    templates::join_blocks([
                        if enum_def.is_flat() {
                            render_flat_enum(enum_def)
                        } else {
                            render_tagged_enum(enum_def)
                        },
                        render_enum_associated_functions_dts(enum_def),
                        render_uniffi_trait_functions_dts(
                            enum_def.name(),
                            &enum_def.as_type(),
                            enum_def.uniffi_trait_methods(),
                        ),
                    ])
                }),
        )
    }

    fn render_errors_ets(&self) -> String {
        templates::join_blocks(
            self.ci
                .enum_definitions()
                .iter()
                .filter(|enum_def| self.ci.is_name_used_as_error(enum_def.name()))
                .map(|enum_def| {
                    let name = public_type_name(enum_def.name());
                    let variants = enum_def
                        .variants()
                        .iter()
                        .map(|variant| render_error_variant(&name, variant))
                        .collect();
                    templates::api_error(render_doc(enum_def.docstring(), ""), name, variants)
                }),
        )
    }

    fn render_errors_dts(&self) -> String {
        templates::join_blocks(
            self.ci
                .enum_definitions()
                .iter()
                .filter(|enum_def| self.ci.is_name_used_as_error(enum_def.name()))
                .map(|enum_def| {
                    let name = public_type_name(enum_def.name());
                    let variants = enum_def
                        .variants()
                        .iter()
                        .map(|variant| render_error_variant(&name, variant))
                        .collect();
                    templates::api_error_dts(render_doc(enum_def.docstring(), ""), name, variants)
                }),
        )
    }

    fn render_objects_ets(&self) -> String {
        templates::join_blocks(self.ci.object_definitions().iter().map(|object| {
            templates::join_blocks([
                if object.has_callback_interface() {
                    templates::join_blocks([
                        render_callback_interface_ets(object),
                        render_callback_object_proxy_ets(self.ci, object),
                    ])
                } else {
                    render_object_ets(self.ci, object)
                },
                render_uniffi_trait_functions_ets(
                    self.ci,
                    object.name(),
                    &object.as_type(),
                    object.uniffi_trait_methods(),
                ),
            ])
        }))
    }

    fn render_objects_dts(&self) -> String {
        templates::join_blocks(self.ci.object_definitions().iter().map(|object| {
            templates::join_blocks([
                if object.has_callback_interface() {
                    render_callback_interface_dts(object)
                } else {
                    render_object_dts(object)
                },
                render_uniffi_trait_functions_dts(
                    object.name(),
                    &object.as_type(),
                    object.uniffi_trait_methods(),
                ),
            ])
        }))
    }

    fn render_callback_interfaces_ets(&self) -> String {
        templates::join_blocks(
            self.ci
                .callback_interface_definitions()
                .iter()
                .map(render_callback_interface_definition_ets),
        )
    }

    fn render_callback_interfaces_dts(&self) -> String {
        self.render_callback_interfaces_ets()
    }

    fn render_callback_converters_ets(&self) -> String {
        templates::join_blocks(
            self.ci
                .callback_interface_definitions()
                .iter()
                .map(|callback| {
                    render_callback_interface_converter_ets(
                        self.ci,
                        callback.name(),
                        &callback.methods(),
                        None,
                    )
                })
                .chain(
                    self.ci
                        .object_definitions()
                        .iter()
                        .filter(|object| object.has_callback_interface())
                        .map(|object| {
                            render_callback_interface_converter_ets(
                                self.ci,
                                object.name(),
                                &object.methods(),
                                Some(render_callback_object_handle_hooks(object)),
                            )
                        }),
                ),
        )
    }

    fn render_functions_ets(&self) -> String {
        templates::join_blocks(self.ci.function_definitions().iter().map(|function| {
            let call = render_call_expression(
                &format!("native.{}", native_member_name(function.ffi_func().name())),
                render_call_arguments(self.ci, &function.arguments()),
            );
            let has_return = function.return_type().is_some() || function.is_async();
            let return_call = if function.is_async() && function.return_type().is_some() {
                format!("await __arktsAwaitNative({call})")
            } else if function.is_async() {
                format!("await {call}")
            } else {
                call.clone()
            };
            templates::api_function(templates::ApiFunctionArgs {
                doc: render_doc(function.docstring(), ""),
                is_async: function.is_async(),
                name: member_name(function.name()),
                arguments: render_arguments(&function.arguments()),
                return_type: render_return_type(function.return_type(), function.is_async()),
                has_return,
                call_expr: call,
                return_expr: if has_return {
                    ApiTypeConverterRenderer::render_lifted_return(
                        &return_call,
                        function.return_type(),
                        false,
                    )
                } else {
                    String::new()
                },
                throws_lifter: render_throws_lifter(function.throws_type()),
            })
        }))
    }

    fn render_functions_dts(&self) -> String {
        templates::join_blocks(self.ci.function_definitions().iter().map(|function| {
            templates::api_function_dts(
                render_doc(function.docstring(), ""),
                member_name(function.name()),
                render_arguments(&function.arguments()),
                render_return_type(function.return_type(), function.is_async()),
            )
        }))
    }
}

fn render_external_imports(
    ci: &ComponentInterface,
    spec: &ArktsPackageSpec,
    include_converters: bool,
) -> String {
    let mut imports_by_package = BTreeMap::<String, BTreeSet<String>>::new();
    for type_ in ci.iter_external_types() {
        let Some(crate_name) = type_.crate_name() else {
            continue;
        };
        let Some(package) = spec.external_package_for_crate(crate_name) else {
            continue;
        };
        let imports = imports_by_package
            .entry(package.package_name.clone())
            .or_default();
        imports.extend(external_import_symbols(type_, include_converters));
    }

    imports_by_package
        .into_iter()
        .map(|(package_name, imports)| {
            let imports = imports.into_iter().collect::<Vec<_>>().join(", ");
            format!("import {{ {imports} }} from '{package_name}';")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn external_import_symbols(type_: &Type, include_converters: bool) -> BTreeSet<String> {
    let mut imports = BTreeSet::new();
    if let Some(name) = type_.name() {
        imports.insert(public_type_name(name));
    }
    if !include_converters {
        return imports;
    }

    match type_ {
        Type::Record { .. } | Type::Enum { .. } => {
            push_buffer_converter_imports(&mut imports, type_);
        }
        Type::Custom { .. } if matches!(FfiType::from(type_), FfiType::RustBuffer(_)) => {
            push_buffer_converter_imports(&mut imports, type_);
        }
        Type::Object { name, imp, .. } => {
            if imp.has_callback_interface() {
                imports.insert(format!("__arktsLower{}", converter_suffix(type_)));
                imports.insert(format!("__arktsLift{}", converter_suffix(type_)));
            } else {
                imports.insert(format!("__arktsClone{}", public_type_name(name)));
            }
        }
        Type::CallbackInterface { .. } => {
            imports.insert(format!("__arktsLower{}", converter_suffix(type_)));
        }
        _ => {}
    }
    imports
}

fn push_buffer_converter_imports(imports: &mut BTreeSet<String>, type_: &Type) {
    let suffix = converter_suffix(type_);
    imports.insert(format!("__arktsLower{suffix}"));
    imports.insert(format!("__arktsLift{suffix}"));
    imports.insert(format!("__arktsWrite{suffix}"));
    imports.insert(format!("__arktsRead{suffix}"));
}

fn render_flat_enum(enum_def: &Enum) -> String {
    let variants = enum_def
        .variants()
        .iter()
        .enumerate()
        .map(|(index, variant)| {
            let value = (index + 1).to_string();
            templates::ApiEnumVariant {
                doc: render_doc(variant.docstring(), "  "),
                name: public_variant_name(variant.name()),
                value,
            }
        })
        .collect();
    templates::api_flat_enum(
        render_doc(enum_def.docstring(), ""),
        public_type_name(enum_def.name()),
        variants,
    )
}

fn render_enum_associated_functions_ets(ci: &ComponentInterface, enum_def: &Enum) -> String {
    templates::join_blocks(
        enum_def
            .constructors()
            .iter()
            .map(|constructor| {
                render_compound_constructor_ets(
                    enum_def.name(),
                    constructor,
                    render_call_arguments(ci, &constructor.arguments()),
                )
            })
            .chain(enum_def.methods().iter().map(|method| {
                let mut call_args = vec![render_lowered_value(ci, "value", &enum_def.as_type())];
                call_args.extend(render_call_arguments(ci, &method.arguments()));
                render_compound_method_ets(enum_def.name(), method, call_args)
            })),
    )
}

fn render_enum_associated_functions_dts(enum_def: &Enum) -> String {
    templates::join_blocks(
        enum_def
            .constructors()
            .iter()
            .map(|constructor| render_compound_constructor_dts(enum_def.name(), constructor))
            .chain(enum_def.methods().iter().map(|method| {
                render_compound_method_dts(enum_def.name(), &enum_def.as_type(), method)
            })),
    )
}

fn render_uniffi_trait_functions_ets(
    ci: &ComponentInterface,
    type_name: &str,
    self_type: &Type,
    methods: UniffiTraitMethods,
) -> String {
    templates::join_blocks([
        methods
            .debug_fmt
            .as_ref()
            .map(|method| {
                render_uniffi_trait_function_ets(ci, type_name, self_type, "debug", method)
            })
            .unwrap_or_default(),
        methods
            .display_fmt
            .as_ref()
            .map(|method| {
                render_uniffi_trait_function_ets(ci, type_name, self_type, "display", method)
            })
            .unwrap_or_default(),
        methods
            .eq_eq
            .as_ref()
            .map(|method| {
                render_uniffi_trait_function_ets(ci, type_name, self_type, "equals", method)
            })
            .unwrap_or_default(),
        methods
            .eq_ne
            .as_ref()
            .map(|method| {
                render_uniffi_trait_function_ets(ci, type_name, self_type, "not_equals", method)
            })
            .unwrap_or_default(),
        methods
            .hash_hash
            .as_ref()
            .map(|method| {
                render_uniffi_trait_function_ets(ci, type_name, self_type, "hash", method)
            })
            .unwrap_or_default(),
        methods
            .ord_cmp
            .as_ref()
            .map(|method| {
                render_uniffi_trait_function_ets(ci, type_name, self_type, "compare", method)
            })
            .unwrap_or_default(),
    ])
}

fn render_uniffi_trait_functions_dts(
    type_name: &str,
    self_type: &Type,
    methods: UniffiTraitMethods,
) -> String {
    templates::join_blocks([
        methods
            .debug_fmt
            .as_ref()
            .map(|method| render_uniffi_trait_function_dts(type_name, self_type, "debug", method))
            .unwrap_or_default(),
        methods
            .display_fmt
            .as_ref()
            .map(|method| render_uniffi_trait_function_dts(type_name, self_type, "display", method))
            .unwrap_or_default(),
        methods
            .eq_eq
            .as_ref()
            .map(|method| render_uniffi_trait_function_dts(type_name, self_type, "equals", method))
            .unwrap_or_default(),
        methods
            .eq_ne
            .as_ref()
            .map(|method| {
                render_uniffi_trait_function_dts(type_name, self_type, "not_equals", method)
            })
            .unwrap_or_default(),
        methods
            .hash_hash
            .as_ref()
            .map(|method| render_uniffi_trait_function_dts(type_name, self_type, "hash", method))
            .unwrap_or_default(),
        methods
            .ord_cmp
            .as_ref()
            .map(|method| render_uniffi_trait_function_dts(type_name, self_type, "compare", method))
            .unwrap_or_default(),
    ])
}

fn render_uniffi_trait_function_ets(
    ci: &ComponentInterface,
    type_name: &str,
    self_type: &Type,
    name: &str,
    method: &Method,
) -> String {
    let mut arguments = vec![templates::ApiArgument {
        name: "value".to_string(),
        type_name: render_public_type(self_type),
    }];
    arguments.extend(render_arguments(&method.arguments()));

    let mut call_args = vec![render_lowered_value(ci, "value", self_type)];
    call_args.extend(render_call_arguments(ci, &method.arguments()));

    render_callable_function_ets(
        render_doc(method.docstring(), ""),
        compound_member_name(type_name, name),
        arguments,
        method.return_type(),
        method.is_async(),
        method.throws_type(),
        native_member_name(method.ffi_func().name()),
        call_args,
    )
}

fn render_uniffi_trait_function_dts(
    type_name: &str,
    self_type: &Type,
    name: &str,
    method: &Method,
) -> String {
    let mut arguments = vec![templates::ApiArgument {
        name: "value".to_string(),
        type_name: render_public_type(self_type),
    }];
    arguments.extend(render_arguments(&method.arguments()));
    templates::api_function_dts(
        render_doc(method.docstring(), ""),
        compound_member_name(type_name, name),
        arguments,
        render_return_type(method.return_type(), method.is_async()),
    )
}

fn render_tagged_enum(enum_def: &Enum) -> String {
    let variants = enum_def
        .variants()
        .iter()
        .map(|variant| templates::ApiTaggedEnumVariant {
            fields: render_variant_shape(variant),
        })
        .collect();
    templates::api_tagged_enum(
        render_doc(enum_def.docstring(), ""),
        public_type_name(enum_def.name()),
        variants,
    )
}

fn render_record_fields(record: &Record) -> Vec<templates::ApiField> {
    record
        .fields()
        .iter()
        .map(|field| {
            let type_ = field.as_type();
            templates::ApiField {
                doc: render_doc(field.docstring(), "  "),
                name: member_name(field.name()),
                optional: matches!(type_, Type::Optional { .. }),
                type_name: render_public_type(&type_),
            }
        })
        .collect()
}

fn render_record_field_arguments(record: &Record) -> Vec<templates::ApiArgument> {
    record
        .fields()
        .iter()
        .map(|field| templates::ApiArgument {
            name: member_name(field.name()),
            type_name: render_public_type(&field.as_type()),
        })
        .collect()
}

fn render_record_class_ets(ci: &ComponentInterface, record: &Record) -> String {
    let type_name = public_type_name(record.name());
    let constructors = record
        .constructors()
        .iter()
        .map(|constructor| {
            render_compound_constructor_method_ets(
                record.name(),
                constructor,
                render_call_arguments(ci, &constructor.arguments()),
            )
        })
        .collect();
    let methods = record
        .methods()
        .iter()
        .map(|method| {
            let mut call_args = vec![format!("__arktsLower{}(this)", type_name)];
            call_args.extend(render_call_arguments(ci, &method.arguments()));
            render_compound_method_member_ets(method, call_args)
        })
        .collect();
    templates::api_record_class(
        render_doc(record.docstring(), ""),
        type_name,
        render_record_fields(record),
        render_record_field_arguments(record),
        constructors,
        methods,
    )
}

fn render_record_class_dts(record: &Record) -> String {
    templates::api_record_class_dts(
        render_doc(record.docstring(), ""),
        public_type_name(record.name()),
        render_record_fields(record),
        render_record_field_arguments(record),
        record
            .constructors()
            .iter()
            .map(|constructor| templates::ApiConstructor {
                is_async: constructor.is_async(),
                name: constructor_member_name(constructor),
                arguments: render_arguments(&constructor.arguments()),
                return_type: render_return_type(constructor.return_type(), constructor.is_async()),
                return_expr: String::new(),
                throws_lifter: String::new(),
            })
            .collect(),
        record
            .methods()
            .iter()
            .map(|method| templates::ApiMethod {
                name: member_name(method.name()),
                arguments: render_arguments(&method.arguments()),
                return_type: render_return_type(method.return_type(), method.is_async()),
            })
            .collect(),
    )
}

fn render_variant_shape(variant: &Variant) -> String {
    let mut fields = vec![format!("tag: '{}'", public_variant_name(variant.name()))];
    for (index, field) in variant.fields().iter().enumerate() {
        let field_name = variant_field_name(field.name(), index);
        fields.push(format!(
            "{}: {}",
            field_name,
            render_public_type(&field.as_type())
        ));
    }
    format!("{{ {} }}", fields.join("; "))
}

fn render_error_variant(error_name: &str, variant: &Variant) -> templates::ApiErrorVariant {
    let field_names = variant
        .fields()
        .iter()
        .enumerate()
        .map(|(index, field)| variant_field_name(field.name(), index))
        .collect::<Vec<_>>();
    let factory_arguments = variant
        .fields()
        .iter()
        .zip(field_names.iter())
        .map(|(field, name)| templates::ApiArgument {
            name: name.clone(),
            type_name: render_public_type(&field.as_type()),
        })
        .collect::<Vec<_>>();
    let payload_class = format!(
        "{}{}Payload",
        error_name,
        public_variant_name(variant.name())
    );
    let payload_args = field_names.join(", ");
    templates::ApiErrorVariant {
        name: member_name(variant.name()),
        variant: public_variant_name(variant.name()),
        payload_class: payload_class.clone(),
        factory_arguments,
        payload_expr: format!("new {payload_class}({payload_args})"),
    }
}

fn variant_field_name(name: &str, index: usize) -> String {
    if name.is_empty() {
        format!("value{index}")
    } else {
        member_name(name)
    }
}

fn render_callback_interface_ets(object: &Object) -> String {
    let methods = object
        .methods()
        .iter()
        .map(|method| templates::ApiMethod {
            name: member_name(method.name()),
            arguments: render_arguments(&method.arguments()),
            return_type: render_return_type(method.return_type(), method.is_async()),
        })
        .collect();
    templates::api_callback_interface(
        render_doc(object.docstring(), ""),
        public_type_name(object.name()),
        methods,
    )
}

fn render_callback_interface_dts(object: &Object) -> String {
    render_callback_interface_ets(object)
}

fn render_callback_interface_definition_ets(callback: &CallbackInterface) -> String {
    let methods = callback
        .methods()
        .iter()
        .map(|method| templates::ApiMethod {
            name: member_name(method.name()),
            arguments: render_arguments(&method.arguments()),
            return_type: render_return_type(method.return_type(), method.is_async()),
        })
        .collect();
    templates::api_callback_interface(
        render_doc(callback.docstring(), ""),
        public_type_name(callback.name()),
        methods,
    )
}

fn callback_object_proxy_name(name: &str) -> String {
    format!("__Arkts{}Proxy", public_type_name(name))
}

fn render_callback_interface_converter_ets(
    ci: &ComponentInterface,
    name: &str,
    methods: &[&Method],
    handle_hooks: Option<templates::ApiCallbackConverterHandleHooks>,
) -> String {
    let type_name = public_type_name(name);
    let methods = methods
        .iter()
        .map(|method| {
            let call = render_call_expression(
                &format!("value.{}", member_name(method.name())),
                render_callback_lifted_arguments(&method.arguments()),
            );
            let return_type = method.return_type();
            let ffi_return_type = render_callback_ffi_return_type(return_type, method.is_async());
            let can_snapshot_return = methods.len() == 1
                && !method.is_async()
                && method.arguments().is_empty()
                && matches!(return_type.map(FfiType::from), Some(FfiType::RustBuffer(_)));
            let can_snapshot_container_type = methods.len() == 1
                && !method.is_async()
                && method.arguments().len() == 1
                && matches!(
                    method.arguments().first().map(|argument| argument.as_type()),
                    Some(Type::Enum { name, .. }) if name == "ContainerType"
                )
                && matches!(
                    return_type,
                    Some(Type::Enum { name, .. }) if name == "ContainerID"
                );
            templates::ApiCallbackConverterMethod {
                is_async: method.is_async(),
                name: member_name(method.name()),
                ffi_arguments: render_callback_ffi_arguments(&method.arguments()),
                ffi_return_type,
                has_return: return_type.is_some(),
                can_snapshot_return,
                can_snapshot_container_type,
                call_expr: call,
                lowered_return: return_type
                    .map(|return_type| render_lowered_value(ci, "uniffiResult", return_type))
                    .unwrap_or_default(),
                snapshot_register_function: format!(
                    "uniffiRegisterCallback{}Snapshot{}",
                    type_name,
                    method.name().to_upper_camel_case()
                ),
            }
        })
        .collect();
    templates::api_callback_converter(type_name, methods, handle_hooks)
}

fn render_callback_object_handle_hooks(
    object: &Object,
) -> templates::ApiCallbackConverterHandleHooks {
    templates::ApiCallbackConverterHandleHooks {
        proxy_class_name: callback_object_proxy_name(object.name()),
        clone_symbol: native_member_name(object.ffi_object_clone().name()),
    }
}

fn render_callback_ffi_arguments(arguments: &[&Argument]) -> Vec<templates::ApiArgument> {
    arguments
        .iter()
        .map(|argument| templates::ApiArgument {
            name: format!("{}Ffi", member_name(argument.name())),
            type_name: render_callback_ffi_type(&FfiType::from(&argument.as_type())),
        })
        .collect()
}

fn render_callback_lifted_arguments(arguments: &[&Argument]) -> Vec<String> {
    arguments
        .iter()
        .map(|argument| {
            let name = format!("{}Ffi", member_name(argument.name()));
            ApiTypeConverterRenderer::render_lifted_return(&name, Some(&argument.as_type()), false)
        })
        .collect()
}

fn render_callback_ffi_return_type(return_type: Option<&Type>, is_async: bool) -> String {
    let inner = return_type
        .map(|type_| render_callback_ffi_type(&FfiType::from(type_)))
        .unwrap_or_else(|| "void".to_string());
    if is_async {
        format!("Promise<{inner}>")
    } else {
        inner
    }
}

fn render_callback_ffi_type(type_: &FfiType) -> String {
    match type_ {
        FfiType::RustBuffer(_) | FfiType::ForeignBytes => "Uint8Array".to_string(),
        FfiType::UInt8
        | FfiType::Int8
        | FfiType::UInt16
        | FfiType::Int16
        | FfiType::UInt32
        | FfiType::Int32
        | FfiType::Float32
        | FfiType::Float64
        | FfiType::Callback(_)
        | FfiType::Struct(_)
        | FfiType::Reference(_)
        | FfiType::MutReference(_)
        | FfiType::VoidPointer => "number".to_string(),
        FfiType::UInt64 | FfiType::Int64 | FfiType::Handle => "bigint".to_string(),
        FfiType::RustCallStatus => "unknown".to_string(),
    }
}

fn render_lowered_value(ci: &ComponentInterface, expr: &str, type_: &Type) -> String {
    if let Type::Object { name, imp, .. } = type_ {
        if imp.has_callback_interface() {
            return format!("__arktsLower{}({expr})", public_type_name(name));
        }
        return render_cloned_object_handle(ci, name, expr);
    }
    if matches!(type_, Type::CallbackInterface { .. }) {
        return format!("__arktsLower{}({expr})", converter_suffix(type_));
    }
    match FfiType::from(type_) {
        FfiType::RustBuffer(_) => format!("__arktsLower{}({expr})", converter_suffix(type_)),
        FfiType::ForeignBytes => expr.to_string(),
        FfiType::Handle | FfiType::UInt64 | FfiType::Int64 => expr.to_string(),
        FfiType::Int8 => match type_ {
            Type::Boolean => format!("{expr} ? 1 : 0"),
            _ => expr.to_string(),
        },
        _ => expr.to_string(),
    }
}

fn render_cloned_object_handle(ci: &ComponentInterface, type_name: &str, expr: &str) -> String {
    let object = ci.get_object_definition(type_name);
    if let Some(object) = object {
        let clone_symbol = native_member_name(object.ffi_object_clone().name());
        format!(
            "native.{clone_symbol}(({expr} as object as {{ uniffiHandle: () => bigint }}).uniffiHandle())"
        )
    } else {
        format!("__arktsClone{}({expr})", public_type_name(type_name))
    }
}

fn render_object_ets(ci: &ComponentInterface, object: &Object) -> String {
    let class_name = public_type_name(object.name());
    let primary_constructor = object
        .primary_constructor()
        .filter(|constructor| !constructor.is_async());
    let (
        primary_constructor_arguments,
        primary_constructor_symbol,
        primary_constructor_call_args,
        primary_constructor_throws_lifter,
    ) = primary_constructor
        .map(|constructor| {
            (
                render_arguments(&constructor.arguments()),
                native_member_name(constructor.ffi_func().name()),
                render_call_arguments(ci, &constructor.arguments()),
                render_throws_lifter(constructor.throws_type()),
            )
        })
        .unwrap_or_default();
    let alternate_constructors = object
        .constructors()
        .iter()
        .filter(|constructor| {
            constructor.is_async()
                || !constructor.is_primary_constructor()
                || primary_constructor.is_none()
        })
        .map(|constructor| templates::ApiConstructor {
            return_expr: render_object_constructor_return_expr(
                &class_name,
                constructor.is_async(),
                &native_member_name(constructor.ffi_func().name()),
                &render_call_arguments(ci, &constructor.arguments()),
            ),
            throws_lifter: render_throws_lifter(constructor.throws_type()),
            is_async: constructor.is_async(),
            name: constructor_member_name(constructor),
            arguments: render_arguments(&constructor.arguments()),
            return_type: render_constructor_return_type(&class_name, constructor.is_async()),
        })
        .collect();
    templates::api_object(templates::ApiObjectArgs {
        doc: render_doc(object.docstring(), ""),
        visibility: "export ".to_string(),
        class_name,
        has_primary_constructor: primary_constructor.is_some(),
        primary_constructor_arguments,
        primary_constructor_symbol,
        primary_constructor_call_args,
        primary_constructor_throws_lifter,
        alternate_constructors,
        methods: render_object_methods(ci, object),
        clone_symbol: native_member_name(object.ffi_object_clone().name()),
        free_symbol: native_member_name(object.ffi_object_free().name()),
    })
}

fn render_object_methods(
    ci: &ComponentInterface,
    object: &Object,
) -> Vec<templates::ApiObjectMethod> {
    object
        .methods()
        .iter()
        .map(|method| {
            let call = render_call_expression(
                &format!("native.{}", native_member_name(method.ffi_func().name())),
                render_method_call_arguments(ci, object, &method.arguments()),
            );
            let has_return = method.return_type().is_some() || method.is_async();
            let return_call = if method.is_async() && method.return_type().is_some() {
                format!("await __arktsAwaitNative({call})")
            } else if method.is_async() {
                format!("await {call}")
            } else {
                call.clone()
            };
            templates::ApiObjectMethod {
                is_async: method.is_async(),
                name: member_name(method.name()),
                arguments: render_arguments(&method.arguments()),
                return_type: render_return_type(method.return_type(), method.is_async()),
                has_return,
                call_expr: call,
                return_expr: if has_return {
                    ApiTypeConverterRenderer::render_lifted_return(
                        &return_call,
                        method.return_type(),
                        false,
                    )
                } else {
                    String::new()
                },
                throws_lifter: render_throws_lifter(method.throws_type()),
            }
        })
        .collect()
}

fn render_callback_object_proxy_ets(ci: &ComponentInterface, object: &Object) -> String {
    let class_name = callback_object_proxy_name(object.name());
    templates::api_object(templates::ApiObjectArgs {
        doc: String::new(),
        visibility: String::new(),
        class_name,
        has_primary_constructor: false,
        primary_constructor_arguments: Vec::new(),
        primary_constructor_symbol: String::new(),
        primary_constructor_call_args: Vec::new(),
        primary_constructor_throws_lifter: String::new(),
        alternate_constructors: Vec::new(),
        methods: render_object_methods(
            // Callback proxies are only used for local ArkTS implementations of
            // foreign callback objects. Their methods are never called by user
            // code, but keeping the same lowering avoids a divergent template.
            ci, object,
        ),
        clone_symbol: native_member_name(object.ffi_object_clone().name()),
        free_symbol: native_member_name(object.ffi_object_free().name()),
    })
}

fn render_object_dts(object: &Object) -> String {
    let class_name = public_type_name(object.name());
    let primary_constructor = object
        .primary_constructor()
        .filter(|constructor| !constructor.is_async());
    let primary_constructor_arguments = primary_constructor
        .map(|constructor| render_arguments(&constructor.arguments()))
        .unwrap_or_default();
    let alternate_constructors = object
        .constructors()
        .iter()
        .filter(|constructor| {
            constructor.is_async()
                || !constructor.is_primary_constructor()
                || primary_constructor.is_none()
        })
        .map(|constructor| templates::ApiConstructor {
            is_async: constructor.is_async(),
            name: constructor_member_name(constructor),
            arguments: render_arguments(&constructor.arguments()),
            return_type: render_constructor_return_type(&class_name, constructor.is_async()),
            return_expr: String::new(),
            throws_lifter: String::new(),
        })
        .collect();
    let methods = object
        .methods()
        .iter()
        .map(|method| templates::ApiMethod {
            name: member_name(method.name()),
            arguments: render_arguments(&method.arguments()),
            return_type: render_return_type(method.return_type(), method.is_async()),
        })
        .collect();
    templates::api_object_dts(
        render_doc(object.docstring(), ""),
        class_name,
        primary_constructor.is_some(),
        primary_constructor_arguments,
        alternate_constructors,
        methods,
    )
}

fn render_constructor_return_type(class_name: &str, is_async: bool) -> String {
    if is_async {
        format!("Promise<{class_name}>")
    } else {
        class_name.to_string()
    }
}

fn constructor_member_name(constructor: &uniffi_bindgen::interface::Constructor) -> String {
    if constructor.is_primary_constructor() {
        "new".to_string()
    } else {
        member_name(constructor.name())
    }
}

fn render_compound_constructor_ets(
    type_name: &str,
    constructor: &Constructor,
    call_args: Vec<String>,
) -> String {
    render_callable_function_ets(
        render_doc(constructor.docstring(), ""),
        compound_member_name(type_name, constructor.name()),
        render_arguments(&constructor.arguments()),
        constructor.return_type(),
        constructor.is_async(),
        constructor.throws_type(),
        native_member_name(constructor.ffi_func().name()),
        call_args,
    )
}

fn render_compound_constructor_method_ets(
    _type_name: &str,
    constructor: &Constructor,
    call_args: Vec<String>,
) -> templates::ApiObjectMethod {
    render_callable_member_ets(
        constructor_member_name(constructor),
        render_arguments(&constructor.arguments()),
        constructor.return_type(),
        constructor.is_async(),
        constructor.throws_type(),
        native_member_name(constructor.ffi_func().name()),
        call_args,
    )
}

fn render_compound_constructor_dts(type_name: &str, constructor: &Constructor) -> String {
    templates::api_function_dts(
        render_doc(constructor.docstring(), ""),
        compound_member_name(type_name, constructor.name()),
        render_arguments(&constructor.arguments()),
        render_return_type(constructor.return_type(), constructor.is_async()),
    )
}

fn render_compound_method_ets(type_name: &str, method: &Method, call_args: Vec<String>) -> String {
    let mut arguments = vec![templates::ApiArgument {
        name: "value".to_string(),
        type_name: public_type_name(type_name),
    }];
    arguments.extend(render_arguments(&method.arguments()));
    render_callable_function_ets(
        render_doc(method.docstring(), ""),
        compound_member_name(type_name, method.name()),
        arguments,
        method.return_type(),
        method.is_async(),
        method.throws_type(),
        native_member_name(method.ffi_func().name()),
        call_args,
    )
}

fn render_compound_method_member_ets(
    method: &Method,
    call_args: Vec<String>,
) -> templates::ApiObjectMethod {
    render_callable_member_ets(
        member_name(method.name()),
        render_arguments(&method.arguments()),
        method.return_type(),
        method.is_async(),
        method.throws_type(),
        native_member_name(method.ffi_func().name()),
        call_args,
    )
}

fn render_compound_method_dts(type_name: &str, self_type: &Type, method: &Method) -> String {
    let mut arguments = vec![templates::ApiArgument {
        name: "value".to_string(),
        type_name: render_public_type(self_type),
    }];
    arguments.extend(render_arguments(&method.arguments()));
    templates::api_function_dts(
        render_doc(method.docstring(), ""),
        compound_member_name(type_name, method.name()),
        arguments,
        render_return_type(method.return_type(), method.is_async()),
    )
}

#[allow(clippy::too_many_arguments)]
fn render_callable_function_ets(
    doc: String,
    name: String,
    arguments: Vec<templates::ApiArgument>,
    return_type: Option<&Type>,
    is_async: bool,
    throws_type: Option<&Type>,
    symbol: String,
    call_args: Vec<String>,
) -> String {
    let member = render_callable_member_ets(
        name.clone(),
        arguments.clone(),
        return_type,
        is_async,
        throws_type,
        symbol,
        call_args,
    );
    templates::api_function(templates::ApiFunctionArgs {
        doc,
        is_async,
        name,
        arguments,
        return_type: render_return_type(return_type, is_async),
        has_return: member.has_return,
        call_expr: member.call_expr,
        return_expr: member.return_expr,
        throws_lifter: member.throws_lifter,
    })
}

fn render_callable_member_ets(
    name: String,
    arguments: Vec<templates::ApiArgument>,
    return_type: Option<&Type>,
    is_async: bool,
    throws_type: Option<&Type>,
    symbol: String,
    call_args: Vec<String>,
) -> templates::ApiObjectMethod {
    let call = render_call_expression(&format!("native.{symbol}"), call_args);
    let has_return = return_type.is_some() || is_async;
    let return_call = if is_async && return_type.is_some() {
        format!("await __arktsAwaitNative({call})")
    } else if is_async {
        format!("await {call}")
    } else {
        call.clone()
    };
    templates::ApiObjectMethod {
        is_async,
        name,
        arguments,
        return_type: render_return_type(return_type, is_async),
        has_return,
        call_expr: call,
        return_expr: if has_return {
            ApiTypeConverterRenderer::render_lifted_return(&return_call, return_type, false)
        } else {
            String::new()
        },
        throws_lifter: render_throws_lifter(throws_type),
    }
}

fn render_throws_lifter(throws_type: Option<&Type>) -> String {
    throws_type.map_or_else(String::new, |type_| {
        format!("__arktsLift{}", converter_suffix(type_))
    })
}

fn render_object_constructor_return_expr(
    class_name: &str,
    is_async: bool,
    symbol: &str,
    call_args: &[String],
) -> String {
    let call = render_call_expression(&format!("native.{symbol}"), call_args.to_vec());
    if is_async {
        format!("{class_name}.fromHandle(BigInt(await __arktsAwaitNative({call})))")
    } else {
        format!("{class_name}.fromHandle(BigInt({call}))")
    }
}

fn compound_member_name(type_name: &str, member: &str) -> String {
    member_name(&format!("{type_name}_{member}"))
}

fn record_has_value_api(record: &Record) -> bool {
    !record.constructors().is_empty() || !record.methods().is_empty()
}

fn render_arguments(arguments: &[&Argument]) -> Vec<templates::ApiArgument> {
    arguments
        .iter()
        .map(|argument| templates::ApiArgument {
            name: member_name(argument.name()),
            type_name: render_public_type(&argument.as_type()),
        })
        .collect()
}

fn render_call_arguments(ci: &ComponentInterface, arguments: &[&Argument]) -> Vec<String> {
    arguments
        .iter()
        .map(|argument| {
            ApiTypeConverterRenderer::render_lowered_argument(
                ci,
                argument.name(),
                &argument.as_type(),
            )
        })
        .collect()
}

fn render_method_call_arguments(
    ci: &ComponentInterface,
    object: &Object,
    arguments: &[&Argument],
) -> Vec<String> {
    let clone_symbol = native_member_name(object.ffi_object_clone().name());
    let mut rendered = vec![format!("native.{clone_symbol}(this.uniffiHandle())")];
    rendered.extend(arguments.iter().map(|argument| {
        ApiTypeConverterRenderer::render_lowered_argument(ci, argument.name(), &argument.as_type())
    }));
    rendered
}

fn render_call_expression(callee: &str, arguments: Vec<String>) -> String {
    let args = arguments.join(", ");
    format!("{callee}({args})")
}

fn render_doc(docstring: Option<&str>, indent: &str) -> String {
    let mut out = String::new();
    push_doc(&mut out, docstring, indent);
    out
}
