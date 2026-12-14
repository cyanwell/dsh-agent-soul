use super::ffi_ir::{FfiCallable, FfiCallbackInterface, FfiIr};

#[derive(Debug, Clone)]
pub(crate) struct NativeAdapterIr {
    callables: Vec<FfiCallable>,
    callback_interfaces: Vec<FfiCallbackInterface>,
    rustbuffer_from_bytes_symbol: String,
}

impl NativeAdapterIr {
    pub(crate) fn from_ffi_ir(ffi_ir: &FfiIr) -> Self {
        Self {
            callables: ffi_ir.callables().to_vec(),
            callback_interfaces: ffi_ir.callback_interfaces().to_vec(),
            rustbuffer_from_bytes_symbol: ffi_ir.rustbuffer_from_bytes_symbol().to_string(),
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
