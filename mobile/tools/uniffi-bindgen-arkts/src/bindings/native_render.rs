use super::ffi_ir::{FfiAsyncData, FfiCallable, FfiCallbackInterface, FfiCallbackMethod, FfiIr};
use super::native_ir::NativeAdapterIr;
use super::templates;
use heck::{ToLowerCamelCase, ToShoutySnakeCase, ToSnakeCase, ToUpperCamelCase};
use uniffi_bindgen::interface::{FfiArgument, FfiFunction, FfiType};

pub(crate) struct NativeDtsRenderer<'a> {
    ffi_ir: &'a FfiIr,
}

impl<'a> NativeDtsRenderer<'a> {
    pub(crate) fn new(ffi_ir: &'a FfiIr) -> Self {
        Self { ffi_ir }
    }

    pub(crate) fn render(&self) -> String {
        templates::native_dts(
            templates::generated_header(),
            self.ffi_ir
                .callback_interfaces()
                .iter()
                .map(render_native_callback_register_dts)
                .collect(),
            self.ffi_ir
                .callables()
                .iter()
                .map(render_native_callable_dts)
                .collect(),
        )
    }
}

fn render_native_callback_register_dts(callback: &FfiCallbackInterface) -> String {
    let methods = callback
        .methods()
        .iter()
        .map(|method| templates::NativeCallbackRegisterDtsMethod {
            name: member_name(method.name()),
            arguments: render_native_callback_method_params(method.arguments()),
            return_type: render_native_ffi_return_type(
                method.return_type(),
                method.is_async(),
                async_return_uses_buffer(method.return_type()),
            ),
        })
        .collect();
    templates::native_callback_register_dts(
        callback_type_name(callback.name()),
        methods,
        render_native_callback_snapshot_register_dts(callback),
    )
}

fn render_native_callback_method_params(
    args: &[(String, FfiType)],
) -> Vec<templates::NativeTsParam> {
    args.iter()
        .map(|(name, type_)| templates::NativeTsParam {
            name: member_name(name),
            type_name: render_native_ffi_type(type_),
        })
        .collect()
}

pub(crate) struct NativeAdapterRenderer<'a> {
    native_ir: &'a NativeAdapterIr,
}

impl<'a> NativeAdapterRenderer<'a> {
    pub(crate) fn new(native_ir: &'a NativeAdapterIr) -> Self {
        Self { native_ir }
    }

    pub(crate) fn render_rs(&self) -> String {
        let has_async = native_ir_has_async(self.native_ir);
        let has_callbacks = !self.native_ir.callback_interfaces().is_empty();
        let imports = templates::native_imports_rs(has_callbacks, has_async);

        let support = templates::native_support_rs(
            self.native_ir.rustbuffer_from_bytes_symbol().to_string(),
            has_callbacks,
            has_async,
        );

        let load_body = self
            .native_ir
            .callback_interfaces()
            .iter()
            .map(|callback| templates::native_load_callback_init(callback.name().to_snake_case()))
            .collect::<String>();

        let unload_body = render_unload_body(self.native_ir);

        let callback_interfaces = self
            .native_ir
            .callback_interfaces()
            .iter()
            .map(render_native_callback_interface)
            .collect::<String>();

        let callables = self
            .native_ir
            .callables()
            .iter()
            .map(render_native_adapter_callable)
            .collect::<String>();

        templates::native_adapter_rs(
            imports,
            support,
            load_body,
            unload_body,
            callback_interfaces,
            callables,
        )
    }
}

fn render_unload_body(native_ir: &NativeAdapterIr) -> String {
    let mut lines = Vec::new();
    if native_ir
        .callback_interfaces()
        .iter()
        .any(|callback| callback.methods().iter().any(FfiCallbackMethod::is_async))
    {
        lines.push("    clear_pending_foreign_futures();".to_string());
    }
    lines.extend(native_ir.callback_interfaces().iter().map(|callback| {
        format!(
            "    {}().lock().expect(\"UniFFI callback handle map poisoned\").clear();",
            callback_handles_fn_name(callback)
        )
    }));
    lines.join("\n")
}

fn render_native_callback_interface(callback: &FfiCallbackInterface) -> String {
    let methods = callback
        .methods()
        .iter()
        .map(|method| {
            if method.is_async() {
                render_native_async_callback_method(callback, method)
            } else {
                render_native_sync_callback_method(callback, method)
            }
        })
        .collect::<String>();

    templates::native_callback_interface_rs(
        render_native_callback_struct(callback),
        render_native_callback_vtable(callback),
        render_native_callback_register(callback),
        methods,
        render_native_callback_lifecycle(callback),
    )
}

fn render_native_callback_struct(callback: &FfiCallbackInterface) -> String {
    templates::native_callback_struct_rs(
        callback_struct_name(callback),
        callback_handles_static_name(callback),
        callback_handles_fn_name(callback),
        callback
            .methods()
            .iter()
            .map(|method| templates::NativeCallbackStructMethod {
                field: method_field_name(method.name()),
                tsfn_type: render_callback_field_type(callback, method),
            })
            .collect(),
    )
}

fn render_native_callback_vtable(callback: &FfiCallbackInterface) -> String {
    templates::native_callback_vtable_rs(templates::NativeCallbackVtableArgs {
        vtable_name: callback_vtable_name(callback),
        methods: callback
            .methods()
            .iter()
            .map(|method| templates::NativeCallbackVtableMethod {
                field: method.name().to_snake_case(),
                callback_symbol: method.callback_symbol().to_string(),
                function_name: callback_method_fn_name(callback, method),
            })
            .collect(),
        method_type_definitions: callback
            .methods()
            .iter()
            .map(|method| render_native_callback_method_type(callback, method))
            .collect(),
        foreign_future_types: callback
            .methods()
            .iter()
            .filter(|method| method.is_async())
            .map(|method| render_native_foreign_future_types(method.return_type()))
            .collect(),
        vtable_static: callback_vtable_static_name(callback),
        free_fn: callback_free_fn_name(callback),
        clone_fn: callback_clone_fn_name(callback),
        init_symbol: callback.init_symbol().to_string(),
        init_fn: format!("__arkts_init_callback_{}", callback.name().to_snake_case()),
        init_wrapper_fn: format!("init_callback_{}", callback.name().to_snake_case()),
    })
}

fn render_native_callback_register(callback: &FfiCallbackInterface) -> String {
    templates::native_callback_register_rs(
        format!(
            "uniffi_register_callback_{}",
            callback.name().to_snake_case()
        ),
        callback.name().to_string(),
        callback
            .methods()
            .iter()
            .map(|method| templates::NativeCallbackRegisterMethod {
                field: method_field_name(method.name()),
                function_type: render_callback_function_type(method),
                member_name: member_name(method.name()),
                name: method.name().to_string(),
                wrapper: callback_field_function_wrapper(callback, method),
            })
            .collect(),
        callback_handles_fn_name(callback),
        callback_struct_name(callback),
        render_native_callback_snapshot_registers(callback),
    )
}

fn render_native_callback_snapshot_register_dts(
    callback: &FfiCallbackInterface,
) -> Vec<templates::NativeCallbackSnapshotRegisterDts> {
    callback
        .methods()
        .iter()
        .filter_map(|method| {
            let snapshot_kind = callback_snapshot_kind(callback, method);
            if snapshot_kind == "none" {
                return None;
            }
            Some(templates::NativeCallbackSnapshotRegisterDts {
                function_name: callback_snapshot_register_js_name(callback, method),
                is_arg_map: snapshot_kind == "arg1",
            })
        })
        .collect()
}

fn render_native_callback_snapshot_registers(
    callback: &FfiCallbackInterface,
) -> Vec<templates::NativeCallbackSnapshotRegister> {
    callback
        .methods()
        .iter()
        .filter_map(|method| {
            let snapshot_kind = callback_snapshot_kind(callback, method);
            if snapshot_kind == "none" {
                return None;
            }
            let method_field = method_field_name(method.name());
            let snapshot_expr = match snapshot_kind {
                "return0" => {
                    format!("{method_field}: CallbackRustBufferReturn0::Snapshot(output.as_ref().to_vec()),")
                }
                "arg1" => {
                    format!("{method_field}: CallbackRustBufferReturn1::Snapshots(snapshots),")
                }
                _ => unreachable!("validated callback snapshot kind"),
            };
            Some(templates::NativeCallbackSnapshotRegister {
                function_name: callback_snapshot_register_js_name(callback, method),
                rust_function_name: callback_snapshot_register_rust_name(callback, method),
                handles_fn: callback_handles_fn_name(callback),
                struct_name: callback_struct_name(callback),
                fields: vec![snapshot_expr],
                is_arg_map: snapshot_kind == "arg1",
            })
        })
        .collect()
}

fn callback_field_function_wrapper(
    callback: &FfiCallbackInterface,
    method: &FfiCallbackMethod,
) -> String {
    match callback_snapshot_kind(callback, method) {
        "return0" => "CallbackRustBufferReturn0::Function".to_string(),
        "arg1" => "CallbackRustBufferReturn1::Function".to_string(),
        _ => "callback_identity".to_string(),
    }
}

fn callback_snapshot_kind(
    callback: &FfiCallbackInterface,
    method: &FfiCallbackMethod,
) -> &'static str {
    if callback.methods().len() != 1
        || method.is_async()
        || !matches!(method.return_type(), Some(FfiType::RustBuffer(_)))
    {
        return "none";
    }
    match method.arguments() {
        [] => "return0",
        [(_, FfiType::RustBuffer(_))] => "arg1",
        _ => "none",
    }
}

fn callback_snapshot_register_js_name(
    callback: &FfiCallbackInterface,
    method: &FfiCallbackMethod,
) -> String {
    format!(
        "uniffiRegisterCallback{}Snapshot{}",
        callback_type_name(callback.name()),
        method.name().to_upper_camel_case()
    )
}

fn callback_snapshot_register_rust_name(
    callback: &FfiCallbackInterface,
    method: &FfiCallbackMethod,
) -> String {
    format!(
        "uniffi_register_callback_{}_snapshot_{}",
        callback.name().to_snake_case(),
        method.name().to_snake_case()
    )
}

fn render_native_callback_method_type(
    callback: &FfiCallbackInterface,
    method: &FfiCallbackMethod,
) -> String {
    templates::native_callback_method_type_rs(
        method.callback_symbol().to_string(),
        callback_method_signature(method),
        format!(
            "{}{}Input",
            callback_struct_name(callback),
            method.name().to_upper_camel_case()
        ),
        render_callback_args_tuple(method.arguments()),
    )
}

fn render_native_foreign_future_types(return_type: Option<&FfiType>) -> String {
    templates::native_foreign_future_types_rs(
        foreign_future_result_type_name(return_type),
        return_type.is_some(),
        return_type.map(render_rust_ffi_type).unwrap_or_default(),
        foreign_future_complete_type_name(return_type),
    )
}

fn render_native_sync_callback_method(
    callback: &FfiCallbackInterface,
    method: &FfiCallbackMethod,
) -> String {
    let snapshot_kind = callback_snapshot_kind(callback, method);
    templates::native_callback_method_sync_rs(
        callback_method_fn_name(callback, method),
        callback_method_signature(method),
        callback_handles_fn_name(callback),
        if snapshot_kind == "arg1" {
            String::new()
        } else {
            render_callback_input_lets(method.arguments())
        },
        method_field_name(method.name()),
        callback_call_args_expr(method.arguments()),
        render_callback_write_return(method.return_type(), "result", "call_status"),
        snapshot_kind.to_string(),
        method
            .arguments()
            .first()
            .map(|(name, _)| rust_arg_name(name))
            .unwrap_or_default(),
    )
}

fn render_native_async_callback_method(
    callback: &FfiCallbackInterface,
    method: &FfiCallbackMethod,
) -> String {
    templates::native_callback_method_async_rs(templates::NativeCallbackMethodAsyncArgs {
        function_name: callback_method_fn_name(callback, method),
        signature: callback_method_signature(method),
        handles_fn: callback_handles_fn_name(callback),
        missing_handle_result: callback_result_expr(
            method.return_type(),
            None,
            "unknown UniFFI callback handle",
        ),
        input_lets: render_callback_input_lets(method.arguments()),
        method_field: method_field_name(method.name()),
        call_args: callback_call_args_expr(method.arguments()),
        success_result: callback_result_expr(method.return_type(), Some("value"), ""),
        rejected_result: callback_result_expr(
            method.return_type(),
            None,
            "format!(\"UniFFI async callback rejected: {err}\")",
        ),
        call_error_result: callback_result_expr(
            method.return_type(),
            None,
            "format!(\"UniFFI async callback failed: {err}\")",
        ),
        dispatch_error_result: callback_result_expr(
            method.return_type(),
            None,
            "format!(\"failed to attach UniFFI async callback continuation: {err}\")",
        ),
    })
}

fn render_native_callback_lifecycle(callback: &FfiCallbackInterface) -> String {
    templates::native_callback_lifecycle_rs(
        callback_free_fn_name(callback),
        callback_clone_fn_name(callback),
        callback_handles_fn_name(callback),
    )
}

fn render_native_callable_dts(callable: &FfiCallable) -> String {
    let ffi_func = callable.function();
    format!(
        "export declare function {}({}): {};\n",
        napi_export_name(ffi_func.name()),
        render_native_ffi_params(&ffi_func.arguments()),
        render_native_ffi_return_type(
            callable.exposed_return_type(),
            callable.is_async(),
            async_return_uses_buffer(callable.exposed_return_type()),
        )
    )
}

fn render_native_adapter_callable(callable: &FfiCallable) -> String {
    let ffi_func = callable.function();
    let body = match callable.async_data() {
        Some(async_data) => render_native_adapter_async_body(ffi_func, async_data),
        None => render_native_adapter_body(ffi_func),
    };
    templates::native_callable_rs(
        String::new(),
        napi_export_name(ffi_func.name()),
        symbol_identifier(ffi_func.name()),
        render_native_adapter_callable_params(callable),
        render_rust_ffi_return_type(callable.exposed_return_type(), callable.is_async()),
        body,
    )
}

fn render_native_adapter_body(ffi_func: &FfiFunction) -> String {
    let args = ffi_func.arguments();
    templates::native_callable_body_sync_rs(templates::NativeCallableBodySyncArgs {
        link_name: ffi_func.name().to_string(),
        ffi_params: render_ffi_param_list(&args, ffi_func.has_rust_call_status_arg()),
        has_return: ffi_func.return_type().is_some(),
        ffi_return_type: ffi_func
            .return_type()
            .map(render_rust_ffi_type)
            .unwrap_or_default(),
        lowered_args: args.iter().map(|arg| render_lowered_ffi_arg(arg)).collect(),
        has_call_status: ffi_func.has_rust_call_status_arg(),
        call_args: render_ffi_call_args(&args, ffi_func.has_rust_call_status_arg()),
        lifted_return: render_lifted_ffi_return(ffi_func.return_type()),
    })
}

fn render_native_adapter_async_body(ffi_func: &FfiFunction, async_data: &FfiAsyncData) -> String {
    let args = ffi_func.arguments();
    templates::native_callable_body_async_rs(templates::NativeCallableBodyAsyncArgs {
        link_name: ffi_func.name().to_string(),
        ffi_params: render_ffi_param_list(&args, false),
        poll_symbol: async_data.poll_symbol().to_string(),
        complete_symbol: async_data.complete_symbol().to_string(),
        free_symbol: async_data.free_symbol().to_string(),
        has_return: async_data.return_type().is_some(),
        ffi_return_type: async_data
            .return_type()
            .map(render_rust_ffi_type)
            .unwrap_or_default(),
        lowered_args: args.iter().map(|arg| render_lowered_ffi_arg(arg)).collect(),
        call_args: render_ffi_call_args(&args, false),
        lifted_return: render_lifted_async_ffi_return(async_data.return_type()),
    })
}

fn render_lowered_ffi_arg(arg: &FfiArgument) -> String {
    let name = rust_arg_name(arg.name());
    let expr = match arg.type_() {
        FfiType::UInt8 => format!("{name} as u8"),
        FfiType::Int8 => format!("{name} as i8"),
        FfiType::UInt16 => format!("{name} as u16"),
        FfiType::Int16 => format!("{name} as i16"),
        FfiType::UInt32 => format!("{name} as u32"),
        FfiType::Int32 => format!("{name} as i32"),
        FfiType::UInt64 | FfiType::Handle => format!("bigint_to_u64({name}, \"{name}\")?"),
        FfiType::Int64 => format!("bigint_to_i64({name}, \"{name}\")?"),
        FfiType::Float32 => format!("{name} as f32"),
        FfiType::Float64 => format!("{name} as f64"),
        FfiType::RustBuffer(_) => format!("rustbuffer_from_bytes({name}.as_ref())?"),
        FfiType::ForeignBytes => format!("foreign_bytes({name}.as_ref())?"),
        FfiType::Callback(_)
        | FfiType::Struct(_)
        | FfiType::VoidPointer
        | FfiType::Reference(_)
        | FfiType::MutReference(_) => format!("{name} as *mut std::ffi::c_void"),
        FfiType::RustCallStatus => name.clone(),
    };
    templates::native_lowered_arg_rs(name, expr)
}

fn render_lifted_ffi_return(return_type: Option<&FfiType>) -> String {
    match return_type {
        None => "Ok(())\n".to_string(),
        Some(
            FfiType::UInt8
            | FfiType::UInt16
            | FfiType::UInt32
            | FfiType::Int8
            | FfiType::Int16
            | FfiType::Int32,
        ) => "Ok(ffi_result as i32)\n".to_string(),
        Some(FfiType::UInt64 | FfiType::Handle) => "Ok(u64_to_bigint(ffi_result))\n".to_string(),
        Some(FfiType::Int64) => "Ok(i64_to_bigint(ffi_result))\n".to_string(),
        Some(FfiType::Float32) => "Ok(ffi_result as f32)\n".to_string(),
        Some(FfiType::Float64) => "Ok(ffi_result as f64)\n".to_string(),
        Some(FfiType::RustBuffer(_)) => {
            "Ok(napi_ohos::bindgen_prelude::Uint8Array::from(ffi_result.destroy_into_vec()))\n"
                .to_string()
        }
        Some(FfiType::ForeignBytes) => {
            "Ok(napi_ohos::bindgen_prelude::Uint8Array::from(ffi_result.as_slice().to_vec()))\n"
                .to_string()
        }
        Some(FfiType::Callback(_))
        | Some(FfiType::Struct(_))
        | Some(FfiType::Reference(_))
        | Some(FfiType::MutReference(_))
        | Some(FfiType::VoidPointer) => "Ok(ffi_result as i64)\n".to_string(),
        Some(FfiType::RustCallStatus) => "Ok(())\n".to_string(),
    }
}

fn render_lifted_async_ffi_return(return_type: Option<&FfiType>) -> String {
    render_lifted_ffi_return(return_type)
}

fn render_native_ffi_params(args: &[&FfiArgument]) -> String {
    templates::native_comma_list(
        args.iter()
            .map(|arg| {
                format!(
                    "{}: {}",
                    member_name(arg.name()),
                    render_native_ffi_type(&arg.type_())
                )
            })
            .collect(),
    )
}
fn render_native_adapter_params(args: &[&FfiArgument]) -> String {
    templates::native_comma_list(
        args.iter()
            .map(|arg| {
                format!(
                    "{}: {}",
                    rust_arg_name(arg.name()),
                    render_rust_ffi_napi_type(&arg.type_())
                )
            })
            .collect(),
    )
}

fn render_native_adapter_callable_params(callable: &FfiCallable) -> String {
    let params = render_native_adapter_params(&callable.function().arguments());
    if !callable.is_async() {
        return params;
    }
    if params.is_empty() {
        "env: &napi_ohos::Env".to_string()
    } else {
        format!("env: &napi_ohos::Env, {params}")
    }
}

fn render_ffi_param_list(args: &[&FfiArgument], has_call_status: bool) -> String {
    let mut params = args
        .iter()
        .map(|arg| {
            format!(
                "{}: {}",
                rust_arg_name(arg.name()),
                render_rust_ffi_type(&arg.type_())
            )
        })
        .collect::<Vec<_>>();
    if has_call_status {
        params.push("call_status: &mut RustCallStatus".to_string());
    }
    templates::native_comma_list(params)
}

fn render_ffi_call_args(args: &[&FfiArgument], has_call_status: bool) -> String {
    let mut params = args
        .iter()
        .map(|arg| format!("{}_ffi", rust_arg_name(arg.name())))
        .collect::<Vec<_>>();
    if has_call_status {
        params.push("&mut call_status".to_string());
    }
    templates::native_comma_list(params)
}

fn render_native_ffi_return_type(
    return_type: Option<&FfiType>,
    is_async: bool,
    async_returns_buffer: bool,
) -> String {
    let inner = if is_async && async_returns_buffer {
        "Uint8Array".to_string()
    } else {
        return_type
            .map(render_native_ffi_type)
            .unwrap_or_else(|| "void".to_string())
    };
    if is_async {
        format!("Promise<{inner}>")
    } else {
        inner
    }
}

fn async_return_uses_buffer(return_type: Option<&FfiType>) -> bool {
    matches!(
        return_type,
        Some(FfiType::RustBuffer(_) | FfiType::ForeignBytes)
    )
}

fn render_native_ffi_type(type_: &FfiType) -> String {
    match type_ {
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
        FfiType::RustBuffer(_) | FfiType::ForeignBytes => "Uint8Array".to_string(),
        FfiType::RustCallStatus => "unknown".to_string(),
    }
}

fn render_rust_ffi_napi_type(type_: &FfiType) -> String {
    match type_ {
        FfiType::UInt8
        | FfiType::UInt16
        | FfiType::UInt32
        | FfiType::Int8
        | FfiType::Int16
        | FfiType::Int32 => "i32".to_string(),
        FfiType::UInt64 | FfiType::Int64 | FfiType::Handle => {
            "napi_ohos::bindgen_prelude::BigInt".to_string()
        }
        FfiType::Float32 => "f32".to_string(),
        FfiType::Float64 => "f64".to_string(),
        FfiType::RustBuffer(_) | FfiType::ForeignBytes => {
            "napi_ohos::bindgen_prelude::Uint8Array".to_string()
        }
        FfiType::Callback(_)
        | FfiType::Struct(_)
        | FfiType::Reference(_)
        | FfiType::MutReference(_)
        | FfiType::VoidPointer => "i64".to_string(),
        FfiType::RustCallStatus => "napi_ohos::bindgen_prelude::Unknown".to_string(),
    }
}

fn render_rust_ffi_type(type_: &FfiType) -> String {
    match type_ {
        FfiType::UInt8 => "u8".to_string(),
        FfiType::Int8 => "i8".to_string(),
        FfiType::UInt16 => "u16".to_string(),
        FfiType::Int16 => "i16".to_string(),
        FfiType::UInt32 => "u32".to_string(),
        FfiType::Int32 => "i32".to_string(),
        FfiType::UInt64 | FfiType::Handle => "u64".to_string(),
        FfiType::Int64 => "i64".to_string(),
        FfiType::Float32 => "f32".to_string(),
        FfiType::Float64 => "f64".to_string(),
        FfiType::RustBuffer(_) => "RustBuffer".to_string(),
        FfiType::ForeignBytes => "ForeignBytes".to_string(),
        FfiType::Callback(_)
        | FfiType::Struct(_)
        | FfiType::Reference(_)
        | FfiType::MutReference(_)
        | FfiType::VoidPointer => "*mut std::ffi::c_void".to_string(),
        FfiType::RustCallStatus => "RustCallStatus".to_string(),
    }
}

fn render_rust_ffi_return_type(return_type: Option<&FfiType>, is_async: bool) -> String {
    if is_async {
        let inner = return_type
            .map(|type_| match type_ {
                FfiType::RustBuffer(_) | FfiType::ForeignBytes => {
                    "napi_ohos::bindgen_prelude::Uint8Array".to_string()
                }
                _ => render_rust_ffi_napi_return_type(type_),
            })
            .unwrap_or_else(|| "()".to_string());
        return format!("napi_ohos::bindgen_prelude::PromiseRaw<'_, {inner}>");
    }
    return_type
        .map(render_rust_ffi_napi_return_type)
        .unwrap_or_else(|| "()".to_string())
}

fn render_rust_ffi_napi_return_type(type_: &FfiType) -> String {
    match type_ {
        FfiType::UInt64 | FfiType::Int64 | FfiType::Handle => {
            "napi_ohos::bindgen_prelude::BigInt".to_string()
        }
        _ => render_rust_ffi_napi_type(type_),
    }
}

fn render_callback_function_type(method: &FfiCallbackMethod) -> String {
    format!(
        "Function<{}, {}>",
        render_callback_js_args_type(method.arguments()),
        render_callback_napi_return_type(method.return_type(), method.is_async())
    )
}

fn render_callback_field_type(
    callback: &FfiCallbackInterface,
    method: &FfiCallbackMethod,
) -> String {
    let function_type = format!(
        "CallbackFunction<{}, {}>",
        render_callback_js_args_type(method.arguments()),
        render_callback_napi_return_type(method.return_type(), method.is_async())
    );
    match callback_snapshot_kind(callback, method) {
        "return0" => format!("CallbackRustBufferReturn0<{function_type}>"),
        "arg1" => format!("CallbackRustBufferReturn1<{function_type}>"),
        _ => function_type,
    }
}

fn render_callback_napi_return_type(return_type: Option<&FfiType>, is_async: bool) -> String {
    let value = render_rust_ffi_return_type(return_type, false);
    if is_async {
        format!("napi_ohos::bindgen_prelude::PromiseRaw<'static, {value}>")
    } else {
        value
    }
}

fn render_callback_args_tuple(args: &[(String, FfiType)]) -> String {
    templates::native_tuple(
        args.iter()
            .map(|(_, type_)| render_rust_ffi_napi_type(type_))
            .collect(),
    )
}

fn render_callback_js_args_type(args: &[(String, FfiType)]) -> String {
    if args.is_empty() {
        "()".to_string()
    } else {
        format!("FnArgs<{}>", render_callback_args_tuple(args))
    }
}

fn callback_method_signature(method: &FfiCallbackMethod) -> String {
    let mut params = vec!["uniffi_handle: u64".to_string()];
    params.extend(
        method.arguments().iter().map(|(name, type_)| {
            format!("{}: {}", rust_arg_name(name), render_rust_ffi_type(type_))
        }),
    );
    if method.is_async() {
        params.push(format!(
            "uniffi_future_callback: {}, uniffi_callback_data: u64, uniffi_out_dropped_callback: &mut uniffi::ForeignFutureDroppedCallbackStruct",
            foreign_future_complete_type_name(method.return_type())
        ));
    } else {
        let out_return = if let Some(return_type) = method.return_type() {
            format!("*mut {}", render_rust_ffi_type(return_type))
        } else {
            "*mut std::ffi::c_void".to_string()
        };
        params.push(format!("uniffi_out_return: {out_return}"));
        params.push("call_status: &mut RustCallStatus".to_string());
    }
    templates::native_comma_list(params)
}

fn render_callback_input_lets(args: &[(String, FfiType)]) -> String {
    args.iter()
        .map(|(name, type_)| {
            let name = rust_arg_name(name);
            let expr = match type_ {
                FfiType::UInt8 | FfiType::UInt16 | FfiType::UInt32 => {
                    format!("{name} as i32")
                }
                FfiType::Int8 | FfiType::Int16 | FfiType::Int32 => {
                    format!("{name} as i32")
                }
                FfiType::UInt64 | FfiType::Handle => format!("{name} as i64"),
                FfiType::Int64 => format!("{name} as i64"),
                FfiType::Float32 => format!("{name} as f32"),
                FfiType::Float64 => format!("{name} as f64"),
                FfiType::RustBuffer(_) => {
                    format!(
                        "napi_ohos::bindgen_prelude::Uint8Array::from({name}.destroy_into_vec())"
                    )
                }
                FfiType::ForeignBytes => {
                    format!(
                        "napi_ohos::bindgen_prelude::Uint8Array::from({name}.as_slice().to_vec())"
                    )
                }
                FfiType::Callback(_)
                | FfiType::Struct(_)
                | FfiType::Reference(_)
                | FfiType::MutReference(_)
                | FfiType::VoidPointer => format!("{name} as i64"),
                FfiType::RustCallStatus => name.clone(),
            };
            templates::native_callback_input_let_rs(callback_napi_arg_name(&name), expr)
        })
        .collect()
}

fn callback_input_expr(args: &[(String, FfiType)]) -> String {
    templates::native_tuple(
        args.iter()
            .map(|(name, _)| callback_napi_arg_name(&rust_arg_name(name)))
            .collect(),
    )
}

fn callback_call_args_expr(args: &[(String, FfiType)]) -> String {
    if args.is_empty() {
        "()".to_string()
    } else {
        format!("FnArgs::from({})", callback_input_expr(args))
    }
}

fn render_callback_write_return(
    return_type: Option<&FfiType>,
    value_name: &str,
    status_name: &str,
) -> String {
    templates::native_callback_write_return_rs(
        return_type.is_none(),
        matches!(return_type, Some(FfiType::RustBuffer(_))),
        status_name.to_string(),
        value_name.to_string(),
        return_type
            .map(|type_| callback_ffi_return_expr(type_, value_name))
            .unwrap_or_default(),
    )
}

fn callback_result_expr(
    return_type: Option<&FfiType>,
    value_name: Option<&str>,
    error_expr: &str,
) -> String {
    let result_type = foreign_future_result_type_name(return_type);
    let call_status_expr = if value_name.is_some() {
        String::new()
    } else {
        format!(
            "callback_error({})",
            callback_error_message_expr(error_expr)
        )
    };
    templates::native_callback_result_expr_rs(templates::NativeCallbackResultExpr {
        result_type,
        has_value: value_name.is_some(),
        is_void: return_type.is_none(),
        is_rust_buffer: matches!(return_type, Some(FfiType::RustBuffer(_))),
        value_name: value_name.unwrap_or_default().to_string(),
        return_expr: return_type
            .zip(value_name)
            .map(|(type_, value_name)| callback_ffi_return_expr(type_, value_name))
            .unwrap_or_default(),
        call_status_expr,
        default_value_expr: return_type
            .map(callback_default_ffi_value)
            .unwrap_or_default(),
    })
}

fn callback_ffi_return_expr(type_: &FfiType, value_name: &str) -> String {
    match type_ {
        FfiType::UInt8 => format!("{value_name} as u8"),
        FfiType::Int8 => format!("{value_name} as i8"),
        FfiType::UInt16 => format!("{value_name} as u16"),
        FfiType::Int16 => format!("{value_name} as i16"),
        FfiType::UInt32 => format!("{value_name} as u32"),
        FfiType::Int32 => format!("{value_name} as i32"),
        FfiType::UInt64 | FfiType::Handle => format!("{value_name} as u64"),
        FfiType::Int64 => format!("{value_name} as i64"),
        FfiType::Float32 => format!("{value_name} as f32"),
        FfiType::Float64 => format!("{value_name} as f64"),
        FfiType::RustBuffer(_) => "return_value".to_string(),
        FfiType::ForeignBytes => {
            format!("foreign_bytes(&{value_name}).unwrap_or_else(|_| ForeignBytes::default())")
        }
        FfiType::Callback(_)
        | FfiType::Struct(_)
        | FfiType::Reference(_)
        | FfiType::MutReference(_)
        | FfiType::VoidPointer => format!("{value_name} as *mut std::ffi::c_void"),
        FfiType::RustCallStatus => "RustCallStatus::default()".to_string(),
    }
}

fn callback_default_ffi_value(type_: &FfiType) -> String {
    match type_ {
        FfiType::UInt8 => "0u8".to_string(),
        FfiType::Int8 => "0i8".to_string(),
        FfiType::UInt16 => "0u16".to_string(),
        FfiType::Int16 => "0i16".to_string(),
        FfiType::UInt32 => "0u32".to_string(),
        FfiType::Int32 => "0i32".to_string(),
        FfiType::UInt64 | FfiType::Handle => "0u64".to_string(),
        FfiType::Int64 => "0i64".to_string(),
        FfiType::Float32 => "0.0f32".to_string(),
        FfiType::Float64 => "0.0f64".to_string(),
        FfiType::RustBuffer(_) => "RustBuffer::default()".to_string(),
        FfiType::ForeignBytes => "ForeignBytes::default()".to_string(),
        FfiType::Callback(_)
        | FfiType::Struct(_)
        | FfiType::Reference(_)
        | FfiType::MutReference(_)
        | FfiType::VoidPointer => "std::ptr::null_mut()".to_string(),
        FfiType::RustCallStatus => "RustCallStatus::default()".to_string(),
    }
}

fn callback_error_message_expr(error_expr: &str) -> String {
    if error_expr.starts_with("format!(") {
        error_expr.to_string()
    } else {
        format!("{error_expr:?}")
    }
}

fn foreign_future_result_type_name(return_type: Option<&FfiType>) -> String {
    format!(
        "ForeignFutureResult{}",
        FfiType::return_type_name(return_type).to_upper_camel_case()
    )
}

fn foreign_future_complete_type_name(return_type: Option<&FfiType>) -> String {
    format!(
        "ForeignFutureComplete{}",
        FfiType::return_type_name(return_type).to_upper_camel_case()
    )
}

fn callback_struct_name(callback: &FfiCallbackInterface) -> String {
    format!("Callback{}", callback_type_name(callback.name()))
}

fn callback_vtable_name(callback: &FfiCallbackInterface) -> String {
    format!(
        "VTableCallbackInterface{}",
        callback_type_name(callback.name())
    )
}

fn callback_vtable_static_name(callback: &FfiCallbackInterface) -> String {
    format!(
        "VTABLE_CALLBACK_INTERFACE_{}",
        callback.name().to_shouty_snake_case()
    )
}

fn callback_handles_static_name(callback: &FfiCallbackInterface) -> String {
    format!(
        "CALLBACK_{}_HANDLES",
        callback.name().to_shouty_snake_case()
    )
}

fn callback_handles_fn_name(callback: &FfiCallbackInterface) -> String {
    format!("callback_{}_handles", callback.name().to_snake_case())
}

fn callback_method_fn_name(callback: &FfiCallbackInterface, method: &FfiCallbackMethod) -> String {
    format!(
        "callback_{}_{}",
        callback.name().to_snake_case(),
        method.name().to_snake_case()
    )
}

fn callback_free_fn_name(callback: &FfiCallbackInterface) -> String {
    format!("uniffi_free_callback_{}", callback.name().to_snake_case())
}

fn callback_clone_fn_name(callback: &FfiCallbackInterface) -> String {
    format!("uniffi_clone_callback_{}", callback.name().to_snake_case())
}

fn method_field_name(name: &str) -> String {
    rust_arg_name(&name.to_snake_case())
}

fn callback_napi_arg_name(name: &str) -> String {
    format!("{name}_napi")
}

fn member_name(name: &str) -> String {
    let candidate = name.to_lower_camel_case();
    if candidate.is_empty() {
        "value".to_string()
    } else if is_reserved(&candidate) {
        format!("{candidate}_")
    } else {
        candidate
    }
}

fn callback_type_name(name: &str) -> String {
    name.to_upper_camel_case()
}

fn rust_arg_name(name: &str) -> String {
    let mut out = String::new();
    for (index, ch) in name.chars().enumerate() {
        let valid = if index == 0 {
            ch == '_' || ch.is_ascii_alphabetic()
        } else {
            ch == '_' || ch.is_ascii_alphanumeric()
        };
        out.push(if valid { ch } else { '_' });
    }
    if out.is_empty() || is_rust_reserved(&out) {
        format!("{out}_")
    } else {
        out
    }
}

fn symbol_identifier(symbol: &str) -> String {
    let mut out = String::new();
    for (index, ch) in symbol.chars().enumerate() {
        let valid = if index == 0 {
            ch == '_' || ch.is_ascii_alphabetic()
        } else {
            ch == '_' || ch.is_ascii_alphanumeric()
        };
        out.push(if valid { ch } else { '_' });
    }
    if out.is_empty() { "_".to_string() } else { out }
}

fn native_ir_has_async(native_ir: &NativeAdapterIr) -> bool {
    native_ir.callables().iter().any(FfiCallable::is_async)
        || native_ir
            .callback_interfaces()
            .iter()
            .any(|callback| callback.methods().iter().any(|method| method.is_async()))
}

fn napi_export_name(symbol: &str) -> String {
    symbol_identifier(symbol).to_lower_camel_case()
}

fn is_reserved(value: &str) -> bool {
    matches!(
        value,
        "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "constructor"
            | "continue"
            | "default"
            | "delete"
            | "do"
            | "else"
            | "enum"
            | "export"
            | "extends"
            | "false"
            | "finally"
            | "for"
            | "function"
            | "if"
            | "import"
            | "in"
            | "instanceof"
            | "new"
            | "null"
            | "return"
            | "super"
            | "switch"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "typeof"
            | "var"
            | "void"
            | "while"
            | "with"
    )
}

fn is_rust_reserved(value: &str) -> bool {
    matches!(
        value,
        "as" | "break"
            | "const"
            | "continue"
            | "crate"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
    )
}
