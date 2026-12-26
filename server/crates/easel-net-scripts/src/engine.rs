//! V8, with the functions of `host.rs`, and limits that keep one bad script from ending the server.

use crate::host::{self, Answer, Args, Op, BUFFER, OPS};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Once};
use std::thread;
use std::time::Duration;

/// How often the watch looks. Time in which the whole computer did nothing counts as one of these.
const LOOK: Duration = Duration::from_millis(50);
/// What a script may still use after its limit, so that there is enough to stop it.
const MORE_MEMORY: usize = 64 * 1024 * 1024;
/// Forgotten promises that are printed at most after a call.
const MAX_REJECTED: usize = 10;

pub enum Arg<'a> {
    Number(f64),
    Text(&'a str),
}

/// Why a call did not finish. Errors that a script throws are caught in JavaScript and rarely get here. Each
/// has where the script was.
#[derive(Debug)]
pub enum Failure {
    Error(String),
    TooLong(String),
    TooMuch(String),
}

/// Has to run in the thread that starts the others. On some processors, only its children may run scripts.
pub fn start_v8() {
    static START: Once = Once::new();
    START.call_once(|| {
        v8::V8::initialize_platform(v8::new_default_platform(1, false).make_shared());
        v8::V8::initialize();
    });
}

pub struct Engine {
    functions: HashMap<&'static str, v8::Global<v8::Function>>,
    context: v8::Global<v8::Context>,
    watch: Arc<Watch>,
    looks: u32,
    // After what is of it, as fields end in this order.
    isolate: v8::OwnedIsolate,
    shared: Box<Shared>,
}

/// For what V8 calls while a script runs, which only gets a pointer.
struct Shared {
    handle: v8::IsolateHandle,
    watch: Arc<Watch>,
    context: RefCell<Option<v8::Global<v8::Context>>>,
    /// Where a script was when it was stopped, and whether that was for its memory.
    stopped: RefCell<Option<(String, bool)>>,
    /// Promises that failed, and nobody asked about them yet.
    rejected: RefCell<Vec<(v8::Global<v8::Promise>, String)>>,
    limit: Cell<usize>,
}

/// A thread of its own looks at how long a call takes.
struct Watch {
    /// How often it may still look before the call has to be done. 0 while nothing runs.
    left: AtomicU32,
    /// Whether that is up for the call that runs now, and not for one that ended meanwhile.
    is_late: AtomicBool,
    is_over: AtomicBool,
}

impl Watch {
    fn begin(&self, looks: u32) {
        self.is_late.store(false, Ordering::SeqCst);
        self.left.store(looks, Ordering::SeqCst);
    }

    fn end(&self) {
        self.left.store(0, Ordering::SeqCst);
    }

    /// Does not count what a script waits for and cannot make faster.
    fn pause<T>(&self, action: impl FnOnce() -> T) -> T {
        let left = self.left.swap(0, Ordering::SeqCst);
        let result = action();
        self.left.store(left, Ordering::SeqCst);
        result
    }

    /// Whether the call takes too long. Only says it once.
    fn look(&self) -> bool {
        let left = self.left.load(Ordering::SeqCst);
        if left == 0 {
            return false;
        }
        let order = Ordering::SeqCst;
        // Unless it ended right now.
        let is_same = self
            .left
            .compare_exchange(left, left - 1, order, order)
            .is_ok();
        if left > 1 || !is_same {
            return false;
        }
        self.is_late.store(true, order);
        true
    }
}

struct SharedPointer(*mut c_void);
unsafe impl Send for SharedPointer {}

impl Engine {
    /// * `limit` - How long a call may take.
    /// * `memory` - Bytes that all scripts together may use.
    pub fn new(limit: Duration, memory: usize) -> Self {
        start_v8();
        let params = v8::CreateParams::default().heap_limits(0, memory);
        let mut isolate = v8::Isolate::new(params);
        let watch = Arc::new(Watch {
            left: AtomicU32::new(0),
            is_late: AtomicBool::new(false),
            is_over: AtomicBool::new(false),
        });
        let shared = Box::new(Shared {
            handle: isolate.thread_safe_handle(),
            watch: watch.clone(),
            context: RefCell::new(None),
            stopped: RefCell::new(None),
            rejected: RefCell::new(Vec::new()),
            limit: Cell::new(memory),
        });
        let pointer = std::ptr::from_ref(&*shared).cast_mut().cast::<c_void>();
        isolate.add_near_heap_limit_callback(near_limit, pointer);
        isolate.set_promise_reject_callback(rejected);
        // For the function above, which gets no pointer.
        isolate.set_data(0, pointer);

        let (watched, handle) = (watch.clone(), isolate.thread_safe_handle());
        let pointer = SharedPointer(pointer);
        thread::spawn(move || {
            let pointer = pointer;
            while !watched.is_over.load(Ordering::Relaxed) {
                thread::sleep(LOOK);
                if watched.look() {
                    handle.request_interrupt(too_long, pointer.0);
                }
            }
        });

        let context = {
            v8::scope!(let scope, &mut isolate);
            let context = v8::Context::new(scope, Default::default());
            let scope = &mut v8::ContextScope::new(scope, context);
            let functions = v8::Object::new(scope);
            for (index, (name, _)) in OPS.iter().enumerate() {
                let data = v8::Integer::new_from_unsigned(scope, index as u32).into();
                let function = v8::Function::builder(callback).data(data).build(scope);
                let name = text(scope, name);
                functions.set(scope, name.into(), function.unwrap().into());
            }
            let store = unsafe {
                v8::ArrayBuffer::new_backing_store_from_ptr(
                    host::buffer().cast(),
                    BUFFER * 8,
                    keep,
                    std::ptr::null_mut(),
                )
            };
            let buffer = v8::ArrayBuffer::with_backing_store(scope, &store.make_shared());
            let numbers = v8::Float64Array::new(scope, buffer, 0, BUFFER).unwrap();
            let name = text(scope, "numbers");
            functions.set(scope, name.into(), numbers.into());
            let name = text(scope, "host");
            context
                .global(scope)
                .set(scope, name.into(), functions.into());
            v8::Global::new(scope, context)
        };
        shared.context.replace(Some(context.clone()));
        Self {
            functions: HashMap::new(),
            context,
            watch,
            looks: (limit.as_millis() / LOOK.as_millis()) as u32 + 1,
            isolate,
            shared,
        }
    }

    /// Runs a file.
    pub fn run(&mut self, name: &str, code: &str) -> Result<(), Failure> {
        self.watch.begin(self.looks);
        let result = {
            v8::scope_with_context!(let scope, &mut self.isolate, &self.context);
            v8::tc_scope!(let scope, scope);
            let (code, resource) = (text(scope, code), text(scope, name));
            let (map, options) = (None, false);
            let origin = v8::ScriptOrigin::new(
                scope,
                resource.into(),
                0,
                0,
                options,
                0,
                map,
                options,
                options,
                options,
                None,
            );
            let script = v8::Script::compile(scope, code, Some(&origin));
            match script.and_then(|script| script.run(scope)) {
                Some(_) => Ok(()),
                None => Err(failure(scope, &self.shared, name)),
            }
        };
        self.watch.end();
        self.recover(&result);
        result
    }

    /// Calls a function of the object `rules`, which gives a text or nothing.
    pub fn call(&mut self, name: &'static str, args: &[Arg]) -> Result<Option<String>, Failure> {
        let result = {
            v8::scope_with_context!(let scope, &mut self.isolate, &self.context);
            if !self.functions.contains_key(name) {
                let global = scope.get_current_context().global(scope);
                let key = text(scope, "rules");
                let rules = global.get(scope, key.into());
                let rules = rules.and_then(|rules| rules.to_object(scope));
                let key = text(scope, name);
                let function = rules.and_then(|rules| rules.get(scope, key.into()));
                let function = function.and_then(|f| v8::Local::<v8::Function>::try_from(f).ok());
                let Some(function) = function else {
                    return Err(Failure::Error(format!("rules.{name} is missing")));
                };
                let function = v8::Global::new(scope, function);
                self.functions.insert(name, function);
            }
            let function = v8::Local::new(scope, &self.functions[name]);
            let values: Vec<v8::Local<v8::Value>> = args
                .iter()
                .map(|arg| match arg {
                    Arg::Number(number) => v8::Number::new(scope, *number).into(),
                    Arg::Text(value) => text(scope, value).into(),
                })
                .collect();
            let receiver = v8::undefined(scope).into();
            v8::tc_scope!(let scope, scope);
            self.watch.begin(self.looks);
            let result = function.call(scope, receiver, &values);
            self.watch.end();
            match result {
                Some(value) => Ok(value.is_string().then(|| value.to_rust_string_lossy(scope))),
                None => Err(failure(scope, &self.shared, "scripts.js")),
            }
        };
        self.recover(&result);
        result
    }

    /// Errors of promises that nobody waited for.
    pub fn take_rejected(&mut self) -> Vec<String> {
        let rejected = self.shared.rejected.take();
        let texts = rejected.into_iter().map(|(_, text)| text);
        texts.take(MAX_REJECTED).collect()
    }

    /// Bytes that scripts use now.
    pub fn memory(&mut self) -> usize {
        self.isolate.get_heap_statistics().total_physical_size()
    }

    /// Lets the next call run after one that had to be stopped.
    fn recover<T>(&mut self, result: &Result<T, Failure>) {
        if let Err(Failure::TooMuch(_) | Failure::TooLong(_)) = result {
            self.isolate.cancel_terminate_execution();
        }
        if let Err(Failure::TooMuch(_)) = result {
            self.isolate.low_memory_notification();
            // The next one gets the same limit again, and not what this one was given to end.
            let pointer = std::ptr::from_ref(&*self.shared).cast_mut().cast();
            let limit = self.shared.limit.get();
            self.isolate
                .remove_near_heap_limit_callback(near_limit, limit);
            self.isolate
                .add_near_heap_limit_callback(near_limit, pointer);
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.watch.is_over.store(true, Ordering::Relaxed);
        self.shared.context.replace(None);
        self.shared.rejected.take();
    }
}

fn text<'s>(scope: &v8::PinScope<'s, '_, ()>, text: &str) -> v8::Local<'s, v8::String> {
    // Only one with more than half a billion letters cannot be made.
    v8::String::new(scope, text).unwrap_or_else(|| v8::String::empty(scope))
}

/// The buffer belongs to `host.rs`.
unsafe extern "C" fn keep(_: *mut c_void, _: usize, _: *mut c_void) {}

unsafe extern "C" fn near_limit(shared: *mut c_void, current: usize, _: usize) -> usize {
    let shared = unsafe { &*shared.cast::<Shared>() };
    shared.stopped.replace(Some((String::new(), true)));
    shared.handle.terminate_execution();
    current + MORE_MEMORY
}

unsafe extern "C" fn too_long(mut isolate: v8::UnsafeRawIsolatePtr, shared: *mut c_void) {
    let shared = unsafe { &*shared.cast::<Shared>() };
    if !shared.watch.is_late.swap(false, Ordering::SeqCst) {
        return; // it asked about a call that ended before
    }
    let isolate = unsafe { v8::Isolate::ref_from_raw_isolate_ptr_mut(&mut isolate) };
    let Some(context) = shared.context.borrow().clone() else {
        return;
    };
    v8::scope_with_context!(let scope, isolate, &context);
    let mut lines = String::new();
    if let Some(trace) = v8::StackTrace::current_stack_trace(scope, 10) {
        for index in 0..trace.get_frame_count() {
            let Some(frame) = trace.get_frame(scope, index) else {
                continue;
            };
            let read = |text: Option<v8::Local<v8::String>>| {
                text.map_or(String::new(), |text| text.to_rust_string_lossy(scope))
            };
            let function = read(frame.get_function_name(scope));
            let file = read(frame.get_script_name(scope));
            let (line, column) = (frame.get_line_number(), frame.get_column());
            lines += &format!("    at {function} ({file}:{line}:{column})\n");
        }
    }
    let lines = lines.trim_end().to_string();
    shared.stopped.replace(Some((lines, false)));
    scope.terminate_execution();
}

/// A promise failed, or somebody asked about one that did.
unsafe extern "C" fn rejected(message: v8::PromiseRejectMessage) {
    v8::callback_scope!(unsafe scope, &message);
    let shared = scope.get_data(0).cast::<Shared>();
    let shared = unsafe { &*shared };
    let promise = v8::Global::new(scope, message.get_promise());
    match message.get_event() {
        v8::PromiseRejectEvent::PromiseRejectWithNoHandler => {
            let text = message.get_value().map_or(String::new(), |error| {
                let own = v8::Local::<v8::Object>::try_from(error).ok();
                let key = text(scope, "stack");
                let stack = own.and_then(|error| error.get(scope, key.into()));
                let stack = stack.filter(|stack| stack.is_string()).unwrap_or(error);
                stack.to_rust_string_lossy(scope)
            });
            shared.rejected.borrow_mut().push((promise, text));
        }
        v8::PromiseRejectEvent::PromiseHandlerAddedAfterReject => {
            let mut rejected = shared.rejected.borrow_mut();
            rejected.retain(|(other, _)| *other != promise);
        }
        _ => {}
    }
}

struct Given<'a, 's, 'i, 'p> {
    scope: &'a v8::PinScope<'s, 'i>,
    args: &'a v8::FunctionCallbackArguments<'p>,
}

impl Args for Given<'_, '_, '_, '_> {
    fn number(&mut self, index: usize) -> f64 {
        let value = self.args.get(index as i32);
        value.number_value(self.scope).unwrap_or(0.0)
    }

    fn text(&mut self, index: usize) -> String {
        self.args.get(index as i32).to_rust_string_lossy(self.scope)
    }
}

fn callback(
    scope: &mut v8::PinScope,
    args: v8::FunctionCallbackArguments,
    mut result: v8::ReturnValue,
) {
    let index = args.data().uint32_value(scope).unwrap_or(0) as usize;
    let op = OPS[index].1;
    let given = &mut Given { scope, args: &args };
    let answer = match op {
        // It reads all files of a scene.
        Op::LoadScene => {
            let shared = given.scope.get_data(0).cast::<Shared>();
            let shared = unsafe { &*shared };
            shared.watch.pause(|| host::call(op, given))
        }
        _ => host::call(op, given),
    };
    match answer {
        Answer::Nothing => {}
        Answer::Number(number) => result.set_double(number),
        Answer::Text(answer) => result.set(text(scope, &answer).into()),
        Answer::Error(why) => {
            let why = text(scope, &why);
            let error = v8::Exception::error(scope, why);
            scope.throw_exception(error);
        }
    }
}

/// Why a file or call did not finish, which `scope` caught.
fn failure(
    scope: &mut v8::PinnedRef<v8::TryCatch<v8::HandleScope>>,
    shared: &Shared,
    file: &str,
) -> Failure {
    if let Some((place, is_memory)) = shared.stopped.take() {
        return match is_memory {
            true => Failure::TooMuch(place),
            false => Failure::TooLong(place),
        };
    }
    let stack = scope.stack_trace();
    let stack = stack.map(|stack| stack.to_rust_string_lossy(scope));
    // Code with a mistake in how it is written never ran, so its stack is empty.
    let stack = stack.filter(|stack| stack.contains("\n    at "));
    let message = scope.message().map(|message| {
        let line = message.get_line_number(scope).unwrap_or(0);
        let text = message.get(scope).to_rust_string_lossy(scope);
        format!(
            "{text}\n    at {file}:{line}:{}",
            message.get_start_column() + 1
        )
    });
    Failure::Error(stack.or(message).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMORY: usize = 32 * 1024 * 1024;

    fn engine(rules: &str) -> Engine {
        let mut engine = Engine::new(Duration::from_millis(200), MEMORY);
        let code = format!("let calls = 0;\nglobalThis.rules = {{ {rules} }};");
        engine.run("scripts.js", &code).unwrap();
        engine
    }

    #[test]
    fn stops_what_does_not_end_and_goes_on() {
        let mut engine = engine(
            "spin() {\n  while (true) calls += 1;\n},
            sleepless: async () => { await null; while (true) calls += 1; },
            name: () => 'fine'",
        );
        let Err(Failure::TooLong(place)) = engine.call("spin", &[]) else {
            panic!("It ended");
        };
        assert!(place.contains("at spin (scripts.js:3:"), "{place}");
        assert_eq!(engine.call("name", &[]).unwrap().as_deref(), Some("fine"));
        // What runs after an `await` counts too.
        let result = engine.call("sleepless", &[]);
        assert!(
            matches!(result, Err(Failure::TooLong(_)) | Ok(None)),
            "{result:?}"
        );
        assert_eq!(engine.call("name", &[]).unwrap().as_deref(), Some("fine"));
    }

    #[test]
    fn stops_what_uses_too_much_memory_each_time() {
        let mut engine = engine(
            "fill() { const all = []; while (true) all.push({ number: calls++ }); },
            deep() { return rules.deep() + 1; }, name: () => 'fine'",
        );
        for _ in 0..2 {
            let result = engine.call("fill", &[]);
            assert!(matches!(result, Err(Failure::TooMuch(_))), "{result:?}");
            assert_eq!(engine.call("name", &[]).unwrap().as_deref(), Some("fine"));
        }
        assert!(engine.memory() < 2 * MEMORY, "{}", engine.memory());
        let Err(Failure::Error(text)) = engine.call("deep", &[]) else {
            panic!("It ended");
        };
        assert!(text.contains("Maximum call stack size exceeded"), "{text}");
    }

    #[test]
    fn hears_of_promises_that_nobody_waits_for() {
        let mut engine = engine(
            "forget() { Promise.reject(new Error('lost')); },
            keep() { const one = Promise.reject(new Error('kept')); one.catch(() => {}); }",
        );
        engine.call("keep", &[]).unwrap();
        assert!(engine.take_rejected().is_empty());
        engine.call("forget", &[]).unwrap();
        let rejected = engine.take_rejected();
        assert_eq!(rejected.len(), 1);
        assert!(
            rejected[0].starts_with("Error: lost\n    at "),
            "{rejected:?}"
        );
        assert!(engine.take_rejected().is_empty());
    }
}
