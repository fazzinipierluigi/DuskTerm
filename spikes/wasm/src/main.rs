//! Compares one guest on wasmtime and wasmi. Build with one host feature.

#[cfg(any(feature = "wasmtime-host", feature = "wasmi-host"))]
const GUEST: &str = r#"(module
  (memory (export "memory") 1)
  (func (export "add") (param i32 i32) (result i32) local.get 0 local.get 1 i32.add)
  (func (export "work") (param $n i32) (result i32) (local $i i32) (local $s i32)
    (block $done (loop $next
      (br_if $done (i32.ge_u (local.get $i) (local.get $n)))
      (local.set $s (i32.add (i32.xor (local.get $s) (local.get $i)) (i32.const 7)))
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br $next)))
    local.get $s)
  (func (export "spin") (loop $forever (br $forever)))
  (func (export "trap") unreachable)
  (func (export "grow") (param i32) (result i32) local.get 0 memory.grow))"#;

#[cfg(any(feature = "wasmtime-host", feature = "wasmi-host"))]
const MEMORY_LIMIT: usize = 2 * 65_536;
#[cfg(any(feature = "wasmtime-host", feature = "wasmi-host"))]
const CALLS: u32 = 1_000_000;
#[cfg(any(feature = "wasmtime-host", feature = "wasmi-host"))]
const WORK: i32 = 50_000_000;
#[cfg(any(feature = "wasmtime-host", feature = "wasmi-host"))]
const INSTANCES: usize = 1_000;

#[cfg(any(feature = "wasmtime-host", feature = "wasmi-host"))]
fn rss_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("VmRSS:"))
                .and_then(|line| line.split_whitespace().nth(1))
                .and_then(|value| value.parse().ok())
        })
        .unwrap_or(0)
}

#[cfg(feature = "wasmtime-host")]
fn run() -> serde_json::Value {
    use std::time::{Duration, Instant};
    use wasmtime::component::{Component, Linker as ComponentLinker};
    use wasmtime::{Config, Engine, Instance, Module, Store, StoreLimits, StoreLimitsBuilder};

    let rss_start = rss_kib();
    let engine = Engine::default();
    let rss_engine = rss_kib();
    let start = Instant::now();
    let module = Module::new(&engine, GUEST).expect("compile");
    let compile_us = start.elapsed().as_secs_f64() * 1e6;
    let rss_module = rss_kib();
    let limits = || StoreLimitsBuilder::new().memory_size(MEMORY_LIMIT).build();
    let mut store: Store<StoreLimits> = Store::new(&engine, limits());
    store.limiter(|state| state);
    let instance = Instance::new(&mut store, &module, &[]).expect("instantiate");
    let rss_instance = rss_kib();

    let start = Instant::now();
    for _ in 0..INSTANCES {
        let mut fresh: Store<StoreLimits> = Store::new(&engine, limits());
        fresh.limiter(|state| state);
        Instance::new(&mut fresh, &module, &[]).expect("instantiate");
    }
    let instantiate_us = start.elapsed().as_secs_f64() * 1e6 / INSTANCES as f64;

    let add = instance.get_typed_func::<(i32, i32), i32>(&mut store, "add").expect("add");
    let start = Instant::now();
    let mut value = 0;
    for _ in 0..CALLS {
        value = add.call(&mut store, (value, 1)).expect("call");
    }
    let call_ns = start.elapsed().as_secs_f64() * 1e9 / f64::from(CALLS);
    assert_eq!(value, CALLS as i32);

    let work = instance.get_typed_func::<i32, i32>(&mut store, "work").expect("work");
    let start = Instant::now();
    let checksum = work.call(&mut store, WORK).expect("work");
    let work_ms = start.elapsed().as_secs_f64() * 1e3;

    let grow = instance.get_typed_func::<i32, i32>(&mut store, "grow").expect("grow");
    let within = grow.call(&mut store, 1).expect("grow");
    let beyond = grow.call(&mut store, 1).expect("grow");
    let memory_limit_enforced = within == 1 && beyond == -1;

    let trap = instance.get_typed_func::<(), ()>(&mut store, "trap").expect("trap");
    let trapped = trap.call(&mut store, ()).is_err();
    let mut after: Store<()> = Store::new(&engine, ());
    let next = Instance::new(&mut after, &module, &[]).expect("instantiate");
    let add_after = next.get_typed_func::<(i32, i32), i32>(&mut after, "add").expect("add");
    let trap_isolated = trapped && add_after.call(&mut after, (2, 3)).expect("call") == 5;

    let mut config = Config::new();
    config.epoch_interruption(true);
    let epoch_engine = Engine::new(&config).expect("engine");
    let epoch_module = Module::new(&epoch_engine, GUEST).expect("compile");
    let mut epoch_store: Store<()> = Store::new(&epoch_engine, ());
    epoch_store.set_epoch_deadline(1);
    let epoch_instance = Instance::new(&mut epoch_store, &epoch_module, &[]).expect("instantiate");
    let spin = epoch_instance.get_typed_func::<(), ()>(&mut epoch_store, "spin").expect("spin");
    let ticker = epoch_engine.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        ticker.increment_epoch();
    });
    let start = Instant::now();
    let runaway_stopped = spin.call(&mut epoch_store, ()).is_err();
    let stop_ms = start.elapsed().as_secs_f64() * 1e3;

    let component = Component::new(
        &engine,
        r#"(component
          (core module $m (func (export "add") (param i32 i32) (result i32) local.get 0 local.get 1 i32.add))
          (core instance $i (instantiate $m))
          (func (export "add") (param "a" s32) (param "b" s32) (result s32) (canon lift (core func $i "add"))))"#,
    )
    .expect("component");
    let mut component_store: Store<()> = Store::new(&engine, ());
    let linker = ComponentLinker::new(&engine);
    let bound = linker.instantiate(&mut component_store, &component).expect("component instance");
    let typed = bound.get_typed_func::<(i32, i32), (i32,)>(&mut component_store, "add").expect("component add");
    let start = Instant::now();
    let mut total = 0;
    for _ in 0..100_000 {
        (total,) = typed.call(&mut component_store, (total, 1)).expect("component call");
    }
    let component_call_ns = start.elapsed().as_secs_f64() * 1e9 / 100_000.0;
    assert_eq!(total, 100_000);

    serde_json::json!({
        "runtime_rss_kib": rss_engine.saturating_sub(rss_start),
        "module_rss_kib": rss_module.saturating_sub(rss_engine),
        "instance_rss_kib": rss_instance.saturating_sub(rss_module),
        "compile_us": compile_us, "instantiate_us": instantiate_us, "call_ns": call_ns,
        "work_ms": work_ms, "checksum": checksum, "memory_limit_enforced": memory_limit_enforced,
        "trap_isolated": trap_isolated, "runaway_stopped": runaway_stopped, "runaway_stop_ms": stop_ms,
        "component_model": true, "component_call_ns": component_call_ns,
    })
}

#[cfg(feature = "wasmi-host")]
fn run() -> serde_json::Value {
    use std::time::Instant;
    use wasmi::{Config, Engine, Instance, Linker, Module, Store, StoreLimits, StoreLimitsBuilder};

    fn instantiate<T>(engine: &Engine, store: &mut Store<T>, module: &Module) -> Instance {
        Linker::<T>::new(engine).instantiate_and_start(store, module).expect("instantiate")
    }

    let bytes = wat::parse_str(GUEST).expect("wat");
    let rss_start = rss_kib();
    let engine = Engine::default();
    let rss_engine = rss_kib();
    let start = Instant::now();
    let module = Module::new(&engine, &bytes[..]).expect("compile");
    let compile_us = start.elapsed().as_secs_f64() * 1e6;
    let rss_module = rss_kib();
    let limits = || StoreLimitsBuilder::new().memory_size(MEMORY_LIMIT).build();
    let mut store: Store<StoreLimits> = Store::new(&engine, limits());
    store.limiter(|state| state);
    let instance = instantiate(&engine, &mut store, &module);
    let rss_instance = rss_kib();

    let start = Instant::now();
    for _ in 0..INSTANCES {
        let mut fresh: Store<StoreLimits> = Store::new(&engine, limits());
        fresh.limiter(|state| state);
        instantiate(&engine, &mut fresh, &module);
    }
    let instantiate_us = start.elapsed().as_secs_f64() * 1e6 / INSTANCES as f64;

    let add = instance.get_typed_func::<(i32, i32), i32>(&store, "add").expect("add");
    let start = Instant::now();
    let mut value = 0;
    for _ in 0..CALLS {
        value = add.call(&mut store, (value, 1)).expect("call");
    }
    let call_ns = start.elapsed().as_secs_f64() * 1e9 / f64::from(CALLS);
    assert_eq!(value, CALLS as i32);

    let work = instance.get_typed_func::<i32, i32>(&store, "work").expect("work");
    let start = Instant::now();
    let checksum = work.call(&mut store, WORK).expect("work");
    let work_ms = start.elapsed().as_secs_f64() * 1e3;

    let grow = instance.get_typed_func::<i32, i32>(&store, "grow").expect("grow");
    let within = grow.call(&mut store, 1).expect("grow");
    let beyond = grow.call(&mut store, 1).expect("grow");
    let memory_limit_enforced = within == 1 && beyond == -1;

    let trap = instance.get_typed_func::<(), ()>(&store, "trap").expect("trap");
    let trapped = trap.call(&mut store, ()).is_err();
    let mut after: Store<()> = Store::new(&engine, ());
    let next = instantiate(&engine, &mut after, &module);
    let add_after = next.get_typed_func::<(i32, i32), i32>(&after, "add").expect("add");
    let trap_isolated = trapped && add_after.call(&mut after, (2, 3)).expect("call") == 5;

    let mut config = Config::default();
    config.consume_fuel(true);
    let fuel_engine = Engine::new(&config);
    let fuel_module = Module::new(&fuel_engine, &bytes[..]).expect("compile");
    let mut fuel_store: Store<()> = Store::new(&fuel_engine, ());
    fuel_store.set_fuel(10_000_000).expect("fuel");
    let fuel_instance = instantiate(&fuel_engine, &mut fuel_store, &fuel_module);
    let spin = fuel_instance.get_typed_func::<(), ()>(&fuel_store, "spin").expect("spin");
    let start = Instant::now();
    let runaway_stopped = spin.call(&mut fuel_store, ()).is_err();
    let stop_ms = start.elapsed().as_secs_f64() * 1e3;

    serde_json::json!({
        "runtime_rss_kib": rss_engine.saturating_sub(rss_start),
        "module_rss_kib": rss_module.saturating_sub(rss_engine),
        "instance_rss_kib": rss_instance.saturating_sub(rss_module),
        "compile_us": compile_us, "instantiate_us": instantiate_us, "call_ns": call_ns,
        "work_ms": work_ms, "checksum": checksum, "memory_limit_enforced": memory_limit_enforced,
        "trap_isolated": trap_isolated, "runaway_stopped": runaway_stopped, "runaway_stop_ms": stop_ms,
        "component_model": false, "component_call_ns": null,
    })
}

#[cfg(not(any(feature = "wasmtime-host", feature = "wasmi-host")))]
fn run() -> serde_json::Value {
    serde_json::json!({"baseline": true})
}

fn main() {
    println!("{}", run());
}
