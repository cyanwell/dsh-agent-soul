use std::collections::BTreeSet;

use uniffi_bindgen::ComponentInterface;
use uniffi_bindgen::interface::{AsType, Callable, FfiType, Function, Type};

#[derive(Debug, Clone)]
pub(crate) struct ApiIr {
    has_async: bool,
    has_objects: bool,
    has_callbacks: bool,
    has_typed_errors: bool,
    has_rustbuffer_values: bool,
    has_temporal_values: bool,
    buffer_types: Vec<Type>,
}

impl ApiIr {
    pub(crate) fn from_component(ci: &ComponentInterface) -> Self {
        let buffer_types = collect_buffer_types(ci);
        let has_temporal_values = buffer_types.iter().any(contains_temporal_type);
        Self {
            has_async: has_async(ci),
            has_objects: ci.has_object_definitions(),
            has_callbacks: ci.has_callback_definitions()
                || ci
                    .object_definitions()
                    .iter()
                    .any(|object| object.has_callback_interface()),
            has_typed_errors: has_typed_errors(ci),
            has_rustbuffer_values: !buffer_types.is_empty(),
            has_temporal_values,
            buffer_types,
        }
    }

    pub(crate) fn has_async(&self) -> bool {
        self.has_async
    }

    pub(crate) fn has_objects(&self) -> bool {
        self.has_objects
    }

    pub(crate) fn has_callbacks(&self) -> bool {
        self.has_callbacks
    }

    pub(crate) fn has_typed_errors(&self) -> bool {
        self.has_typed_errors
    }

    pub(crate) fn has_rustbuffer_values(&self) -> bool {
        self.has_rustbuffer_values
    }

    pub(crate) fn has_temporal_values(&self) -> bool {
        self.has_temporal_values
    }

    pub(crate) fn buffer_types(&self) -> &[Type] {
        &self.buffer_types
    }
}

fn contains_temporal_type(type_: &Type) -> bool {
    match type_ {
        Type::Timestamp | Type::Duration => true,
        Type::Optional { inner_type } | Type::Sequence { inner_type } => {
            contains_temporal_type(inner_type)
        }
        Type::Map {
            key_type,
            value_type,
        } => contains_temporal_type(key_type) || contains_temporal_type(value_type),
        _ => false,
    }
}

fn has_async(ci: &ComponentInterface) -> bool {
    ci.function_definitions().iter().any(Function::is_async)
        || ci.object_definitions().iter().any(|object| {
            object
                .constructors()
                .iter()
                .any(|constructor| constructor.is_async())
                || object.methods().iter().any(|method| method.is_async())
                || uniffi_trait_methods(object.uniffi_trait_methods())
                    .into_iter()
                    .any(|method| method.is_async())
        })
        || ci.record_definitions().iter().any(|record| {
            record
                .constructors()
                .iter()
                .any(|constructor| constructor.is_async())
                || record.methods().iter().any(|method| method.is_async())
                || uniffi_trait_methods(record.uniffi_trait_methods())
                    .into_iter()
                    .any(|method| method.is_async())
        })
        || ci.enum_definitions().iter().any(|enum_def| {
            enum_def
                .constructors()
                .iter()
                .any(|constructor| constructor.is_async())
                || enum_def.methods().iter().any(|method| method.is_async())
                || uniffi_trait_methods(enum_def.uniffi_trait_methods())
                    .into_iter()
                    .any(|method| method.is_async())
        })
}

fn has_typed_errors(ci: &ComponentInterface) -> bool {
    ci.function_definitions()
        .iter()
        .any(|function| function.throws_type().is_some())
        || ci.object_definitions().iter().any(|object| {
            object
                .constructors()
                .iter()
                .any(|constructor| constructor.throws_type().is_some())
                || object
                    .methods()
                    .iter()
                    .any(|method| method.throws_type().is_some())
        })
        || ci.record_definitions().iter().any(|record| {
            record
                .constructors()
                .iter()
                .any(|constructor| constructor.throws_type().is_some())
                || record
                    .methods()
                    .iter()
                    .any(|method| method.throws_type().is_some())
        })
        || ci.enum_definitions().iter().any(|enum_def| {
            enum_def
                .constructors()
                .iter()
                .any(|constructor| constructor.throws_type().is_some())
                || enum_def
                    .methods()
                    .iter()
                    .any(|method| method.throws_type().is_some())
        })
        || ci.callback_interface_definitions().iter().any(|callback| {
            callback
                .methods()
                .iter()
                .any(|method| method.throws_type().is_some())
        })
        || ci.object_definitions().iter().any(|object| {
            object.has_callback_interface()
                && object
                    .methods()
                    .iter()
                    .any(|method| method.throws_type().is_some())
        })
}

fn collect_buffer_types(ci: &ComponentInterface) -> Vec<Type> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for function in ci.function_definitions() {
        for argument in function.arguments() {
            collect_buffer_type(argument.as_type(), &mut seen, &mut out);
        }
        if let Some(type_) = function.return_type() {
            collect_buffer_type(type_.clone(), &mut seen, &mut out);
            if function.is_async() {
                collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
            }
        }
        if let Some(type_) = function.throws_type() {
            collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
        }
    }
    for object in ci.object_definitions() {
        for constructor in object.constructors() {
            for argument in constructor.arguments() {
                collect_buffer_type(argument.as_type(), &mut seen, &mut out);
            }
            if let Some(type_) = constructor.return_type() {
                collect_buffer_type(type_.clone(), &mut seen, &mut out);
                if constructor.is_async() {
                    collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
                }
            }
            if let Some(type_) = constructor.throws_type() {
                collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
            }
        }
        for method in object.methods() {
            for argument in method.arguments() {
                collect_buffer_type(argument.as_type(), &mut seen, &mut out);
            }
            if let Some(type_) = method.return_type() {
                collect_buffer_type(type_.clone(), &mut seen, &mut out);
                if method.is_async() {
                    collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
                }
            }
            if let Some(type_) = method.throws_type() {
                collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
            }
        }
        for method in uniffi_trait_methods(object.uniffi_trait_methods()) {
            collect_buffer_type(object.as_type(), &mut seen, &mut out);
            for argument in method.arguments() {
                collect_buffer_type(argument.as_type(), &mut seen, &mut out);
            }
            if let Some(type_) = method.return_type() {
                collect_buffer_type(type_.clone(), &mut seen, &mut out);
                if method.is_async() {
                    collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
                }
            }
            if let Some(type_) = method.throws_type() {
                collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
            }
        }
    }
    for record in ci.record_definitions() {
        for constructor in record.constructors() {
            for argument in constructor.arguments() {
                collect_buffer_type(argument.as_type(), &mut seen, &mut out);
            }
            if let Some(type_) = constructor.return_type() {
                collect_buffer_type(type_.clone(), &mut seen, &mut out);
                if constructor.is_async() {
                    collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
                }
            }
            if let Some(type_) = constructor.throws_type() {
                collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
            }
        }
        for method in record.methods() {
            collect_buffer_type(record.as_type(), &mut seen, &mut out);
            for argument in method.arguments() {
                collect_buffer_type(argument.as_type(), &mut seen, &mut out);
            }
            if let Some(type_) = method.return_type() {
                collect_buffer_type(type_.clone(), &mut seen, &mut out);
                if method.is_async() {
                    collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
                }
            }
            if let Some(type_) = method.throws_type() {
                collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
            }
        }
        for method in uniffi_trait_methods(record.uniffi_trait_methods()) {
            collect_buffer_type(record.as_type(), &mut seen, &mut out);
            for argument in method.arguments() {
                collect_buffer_type(argument.as_type(), &mut seen, &mut out);
            }
            if let Some(type_) = method.return_type() {
                collect_buffer_type(type_.clone(), &mut seen, &mut out);
                if method.is_async() {
                    collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
                }
            }
            if let Some(type_) = method.throws_type() {
                collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
            }
        }
    }
    for enum_def in ci.enum_definitions() {
        for constructor in enum_def.constructors() {
            for argument in constructor.arguments() {
                collect_buffer_type(argument.as_type(), &mut seen, &mut out);
            }
            if let Some(type_) = constructor.return_type() {
                collect_buffer_type(type_.clone(), &mut seen, &mut out);
                if constructor.is_async() {
                    collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
                }
            }
            if let Some(type_) = constructor.throws_type() {
                collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
            }
        }
        for method in enum_def.methods() {
            collect_buffer_type(enum_def.as_type(), &mut seen, &mut out);
            for argument in method.arguments() {
                collect_buffer_type(argument.as_type(), &mut seen, &mut out);
            }
            if let Some(type_) = method.return_type() {
                collect_buffer_type(type_.clone(), &mut seen, &mut out);
                if method.is_async() {
                    collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
                }
            }
            if let Some(type_) = method.throws_type() {
                collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
            }
        }
        for method in uniffi_trait_methods(enum_def.uniffi_trait_methods()) {
            collect_buffer_type(enum_def.as_type(), &mut seen, &mut out);
            for argument in method.arguments() {
                collect_buffer_type(argument.as_type(), &mut seen, &mut out);
            }
            if let Some(type_) = method.return_type() {
                collect_buffer_type(type_.clone(), &mut seen, &mut out);
                if method.is_async() {
                    collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
                }
            }
            if let Some(type_) = method.throws_type() {
                collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
            }
        }
    }
    for callback in ci.callback_interface_definitions() {
        for method in callback.methods() {
            for argument in method.arguments() {
                collect_buffer_type(argument.as_type(), &mut seen, &mut out);
            }
            if let Some(type_) = method.return_type() {
                collect_buffer_type(type_.clone(), &mut seen, &mut out);
            }
            if let Some(type_) = method.throws_type() {
                collect_explicit_buffer_type(type_.clone(), &mut seen, &mut out);
            }
        }
    }
    collect_local_exported_buffer_types(ci, &mut seen, &mut out);
    out
}

fn collect_local_exported_buffer_types(
    ci: &ComponentInterface,
    seen: &mut BTreeSet<String>,
    out: &mut Vec<Type>,
) {
    for record in ci.record_definitions() {
        collect_buffer_type(record.as_type(), seen, out);
    }
    for enum_def in ci.enum_definitions() {
        collect_explicit_buffer_type(enum_def.as_type(), seen, out);
    }
    for type_ in ci.iter_local_types() {
        if matches!(type_, Type::Custom { .. }) {
            collect_buffer_type(type_.clone(), seen, out);
        }
    }
}

fn uniffi_trait_methods(
    methods: uniffi_bindgen::interface::UniffiTraitMethods,
) -> Vec<uniffi_bindgen::interface::Method> {
    [
        methods.debug_fmt,
        methods.display_fmt,
        methods.eq_eq,
        methods.eq_ne,
        methods.hash_hash,
        methods.ord_cmp,
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn collect_buffer_type(type_: Type, seen: &mut BTreeSet<String>, out: &mut Vec<Type>) {
    if !matches!(FfiType::from(&type_), FfiType::RustBuffer(_)) {
        return;
    }
    collect_explicit_buffer_type(type_, seen, out);
}

fn collect_explicit_buffer_type(type_: Type, seen: &mut BTreeSet<String>, out: &mut Vec<Type>) {
    match &type_ {
        Type::Optional { inner_type } | Type::Sequence { inner_type } => {
            collect_buffer_type((**inner_type).clone(), seen, out);
        }
        Type::Map {
            key_type,
            value_type,
        } => {
            collect_buffer_type((**key_type).clone(), seen, out);
            collect_buffer_type((**value_type).clone(), seen, out);
        }
        _ => {}
    }
    let key = format!("{type_:?}");
    if seen.insert(key) {
        out.push(type_);
    }
}
