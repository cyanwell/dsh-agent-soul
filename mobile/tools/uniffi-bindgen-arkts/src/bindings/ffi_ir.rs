use uniffi_bindgen::ComponentInterface;
use uniffi_bindgen::interface::{
    AsType, Callable, CallbackInterface, FfiFunction, FfiType, Object,
};

#[derive(Debug, Clone)]
pub(crate) struct FfiAsyncData {
    return_type: Option<FfiType>,
    poll_symbol: String,
    complete_symbol: String,
    free_symbol: String,
}

impl FfiAsyncData {
    fn from_callable(callable: &impl Callable, ci: &ComponentInterface) -> Self {
        Self {
            return_type: callable.return_type().map(Into::into),
            poll_symbol: callable.ffi_rust_future_poll(ci),
            complete_symbol: callable.ffi_rust_future_complete(ci),
            free_symbol: callable.ffi_rust_future_free(ci),
        }
    }

    pub(crate) fn return_type(&self) -> Option<&FfiType> {
        self.return_type.as_ref()
    }

    pub(crate) fn poll_symbol(&self) -> &str {
        &self.poll_symbol
    }

    pub(crate) fn complete_symbol(&self) -> &str {
        &self.complete_symbol
    }

    pub(crate) fn free_symbol(&self) -> &str {
        &self.free_symbol
    }
}

#[derive(Debug, Clone)]
pub(crate) struct FfiCallable {
    function: FfiFunction,
    async_data: Option<FfiAsyncData>,
}

impl FfiCallable {
    pub(crate) fn sync(function: FfiFunction) -> Self {
        Self {
            function,
            async_data: None,
        }
    }

    pub(crate) fn async_(function: FfiFunction, async_data: FfiAsyncData) -> Self {
        Self {
            function,
            async_data: Some(async_data),
        }
    }

    pub(crate) fn function(&self) -> &FfiFunction {
        &self.function
    }

    pub(crate) fn is_async(&self) -> bool {
        self.async_data.is_some()
    }

    pub(crate) fn async_data(&self) -> Option<&FfiAsyncData> {
        self.async_data.as_ref()
    }

    pub(crate) fn exposed_return_type(&self) -> Option<&FfiType> {
        self.async_data
            .as_ref()
            .map_or_else(|| self.function.return_type(), FfiAsyncData::return_type)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct FfiIr {
    callables: Vec<FfiCallable>,
    callback_interfaces: Vec<FfiCallbackInterface>,
    rustbuffer_from_bytes_symbol: String,
}

#[derive(Debug, Clone)]
pub(crate) struct FfiCallbackInterface {
    name: String,
    init_symbol: String,
    methods: Vec<FfiCallbackMethod>,
}

impl FfiCallbackInterface {
    fn from_callback_interface(callback: &CallbackInterface) -> Self {
        Self {
            name: callback.name().to_string(),
            init_symbol: callback.ffi_init_callback().name().to_string(),
            methods: callback
                .vtable_methods()
                .into_iter()
                .map(|(ffi_callback, method)| FfiCallbackMethod {
                    name: method.name().to_string(),
                    callback_symbol: ffi_callback.name().to_string(),
                    is_async: method.is_async(),
                    arguments: method
                        .arguments()
                        .into_iter()
                        .map(|argument| {
                            (
                                argument.name().to_string(),
                                FfiType::from(&argument.as_type()),
                            )
                        })
                        .collect(),
                    return_type: method.return_type().map(FfiType::from),
                })
                .collect(),
        }
    }

    fn from_callback_object(object: &Object) -> Self {
        Self {
            name: object.name().to_string(),
            init_symbol: object.ffi_init_callback().name().to_string(),
            methods: object
                .vtable_methods()
                .into_iter()
                .map(|(ffi_callback, method)| FfiCallbackMethod {
                    name: method.name().to_string(),
                    callback_symbol: ffi_callback.name().to_string(),
                    is_async: method.is_async(),
                    arguments: method
                        .arguments()
                        .into_iter()
                        .map(|argument| {
                            (
                                argument.name().to_string(),
                                FfiType::from(&argument.as_type()),
                            )
                        })
                        .collect(),
                    return_type: method.return_type().map(FfiType::from),
                })
                .collect(),
        }
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn init_symbol(&self) -> &str {
        &self.init_symbol
    }

    pub(crate) fn methods(&self) -> &[FfiCallbackMethod] {
        &self.methods
    }
}

#[derive(Debug, Clone)]
pub(crate) struct FfiCallbackMethod {
    name: String,
    callback_symbol: String,
    is_async: bool,
    arguments: Vec<(String, FfiType)>,
    return_type: Option<FfiType>,
}

impl FfiCallbackMethod {
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn callback_symbol(&self) -> &str {
        &self.callback_symbol
    }

    pub(crate) fn is_async(&self) -> bool {
        self.is_async
    }

    pub(crate) fn arguments(&self) -> &[(String, FfiType)] {
        &self.arguments
    }

    pub(crate) fn return_type(&self) -> Option<&FfiType> {
        self.return_type.as_ref()
    }
}

impl FfiIr {
    pub(crate) fn from_component(ci: &ComponentInterface) -> Self {
        let mut callables = Vec::new();
        for function in ci.function_definitions() {
            if function.is_async() {
                callables.push(FfiCallable::async_(
                    function.ffi_func().clone(),
                    FfiAsyncData::from_callable(function, ci),
                ));
            } else {
                callables.push(FfiCallable::sync(function.ffi_func().clone()));
            }
        }
        for object in ci.object_definitions() {
            callables.push(FfiCallable::sync(object.ffi_object_clone().clone()));
            callables.push(FfiCallable::sync(object.ffi_object_free().clone()));
            for constructor in object.constructors() {
                if constructor.is_async() {
                    callables.push(FfiCallable::async_(
                        constructor.ffi_func().clone(),
                        FfiAsyncData::from_callable(constructor, ci),
                    ));
                } else {
                    callables.push(FfiCallable::sync(constructor.ffi_func().clone()));
                }
            }
            for method in object.methods() {
                if method.is_async() {
                    callables.push(FfiCallable::async_(
                        method.ffi_func().clone(),
                        FfiAsyncData::from_callable(method, ci),
                    ));
                } else {
                    callables.push(FfiCallable::sync(method.ffi_func().clone()));
                }
            }
            push_uniffi_trait_callables(object.uniffi_trait_methods(), ci, &mut callables);
        }
        for record in ci.record_definitions() {
            for constructor in record.constructors() {
                if constructor.is_async() {
                    callables.push(FfiCallable::async_(
                        constructor.ffi_func().clone(),
                        FfiAsyncData::from_callable(constructor, ci),
                    ));
                } else {
                    callables.push(FfiCallable::sync(constructor.ffi_func().clone()));
                }
            }
            for method in record.methods() {
                if method.is_async() {
                    callables.push(FfiCallable::async_(
                        method.ffi_func().clone(),
                        FfiAsyncData::from_callable(method, ci),
                    ));
                } else {
                    callables.push(FfiCallable::sync(method.ffi_func().clone()));
                }
            }
            push_uniffi_trait_callables(record.uniffi_trait_methods(), ci, &mut callables);
        }
        for enum_def in ci.enum_definitions() {
            for constructor in enum_def.constructors() {
                if constructor.is_async() {
                    callables.push(FfiCallable::async_(
                        constructor.ffi_func().clone(),
                        FfiAsyncData::from_callable(constructor, ci),
                    ));
                } else {
                    callables.push(FfiCallable::sync(constructor.ffi_func().clone()));
                }
            }
            for method in enum_def.methods() {
                if method.is_async() {
                    callables.push(FfiCallable::async_(
                        method.ffi_func().clone(),
                        FfiAsyncData::from_callable(method, ci),
                    ));
                } else {
                    callables.push(FfiCallable::sync(method.ffi_func().clone()));
                }
            }
            push_uniffi_trait_callables(enum_def.uniffi_trait_methods(), ci, &mut callables);
        }
        let callback_interfaces = ci
            .callback_interface_definitions()
            .iter()
            .map(FfiCallbackInterface::from_callback_interface)
            .chain(
                ci.object_definitions()
                    .iter()
                    .filter(|object| object.has_callback_interface())
                    .map(FfiCallbackInterface::from_callback_object),
            )
            .collect();
        Self {
            callables,
            callback_interfaces,
            rustbuffer_from_bytes_symbol: ci.ffi_rustbuffer_from_bytes().name().to_string(),
        }
    }

    pub(crate) fn callables(&self) -> &[FfiCallable] {
        &self.callables
    }

    pub(crate) fn callback_interfaces(&self) -> &[FfiCallbackInterface] {
        &self.callback_interfaces
    }

    pub(crate) fn rustbuffer_from_bytes_symbol(&self) -> &str {
        &self.rustbuffer_from_bytes_symbol
    }
}

fn push_uniffi_trait_callables(
    methods: uniffi_bindgen::interface::UniffiTraitMethods,
    ci: &ComponentInterface,
    callables: &mut Vec<FfiCallable>,
) {
    for method in [
        methods.debug_fmt.as_ref(),
        methods.display_fmt.as_ref(),
        methods.eq_eq.as_ref(),
        methods.eq_ne.as_ref(),
        methods.hash_hash.as_ref(),
        methods.ord_cmp.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        if method.is_async() {
            callables.push(FfiCallable::async_(
                method.ffi_func().clone(),
                FfiAsyncData::from_callable(method, ci),
            ));
        } else {
            callables.push(FfiCallable::sync(method.ffi_func().clone()));
        }
    }
}
