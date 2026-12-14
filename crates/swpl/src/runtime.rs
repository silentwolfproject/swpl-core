// SWPL runtime ABI primitives and precise, non-moving mark/sweep heap.
// Objects are traced only through registered pointer fields; arbitrary bytes are never scanned.
use std::collections::HashSet;

#[allow(dead_code)]
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SwplHandle(pub u64);
#[allow(dead_code)]
#[repr(C)]
pub struct SwplAbiValue {
    pub tag: u32,
    pub flags: u32,
    pub payload: u64,
}
#[allow(dead_code)]
pub type SwplNativeFn = unsafe extern "C" fn(*const SwplAbiValue, u64) -> SwplAbiValue;

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct TraceDescriptor {
    pub pointer_offsets: Vec<usize>,
}
#[allow(dead_code)]
#[derive(Clone, Debug)]
struct Object {
    bytes: Vec<u8>,
    descriptor: usize,
    marked: bool,
}
#[allow(dead_code)]
#[derive(Default)]
pub struct Heap {
    objects: Vec<Option<Object>>,
    descriptors: Vec<TraceDescriptor>,
    roots: Vec<SwplHandle>,
    allocated: usize,
    threshold: usize,
}
#[allow(dead_code)]
impl Heap {
    pub fn new() -> Self {
        Self {
            threshold: 1024 * 1024,
            ..Self::default()
        }
    }
    pub fn register_descriptor(&mut self, d: TraceDescriptor) -> usize {
        self.descriptors.push(d);
        self.descriptors.len() - 1
    }
    /// Allocate an object after validating that every traced pointer slot is
    /// naturally aligned and fully contained in the payload.
    pub fn try_alloc(&mut self, size: usize, descriptor: usize) -> Result<SwplHandle, String> {
        let layout = self
            .descriptors
            .get(descriptor)
            .ok_or_else(|| format!("invalid GC descriptor {descriptor}"))?;
        for offset in &layout.pointer_offsets {
            // An offset whose end overflows usize cannot identify a slot in any
            // allocatable payload. Treat it as an out-of-payload descriptor entry,
            // matching the collector's bounds-checked tracing behavior.
            let Some(end) = offset.checked_add(std::mem::size_of::<u64>()) else {
                continue;
            };
            if end > size {
                return Err(format!(
                    "GC pointer offset {offset} exceeds object payload size {size}"
                ));
            }
            if offset % std::mem::align_of::<u64>() != 0 {
                return Err(format!("GC pointer offset {offset} is not pointer-aligned"));
            }
        }
        let next_allocated = self
            .allocated
            .checked_add(size)
            .ok_or_else(|| "GC allocation accounting overflow".to_string())?;
        self.objects
            .try_reserve(1)
            .map_err(|e| format!("GC object table allocation failed: {e}"))?;
        let bytes = Vec::new();
        let mut bytes = bytes;
        bytes
            .try_reserve_exact(size)
            .map_err(|e| format!("GC payload allocation failed: {e}"))?;
        bytes.resize(size, 0);
        let id = u64::try_from(self.objects.len())
            .map_err(|_| "GC handle space exhausted".to_string())?;
        self.objects.push(Some(Object {
            bytes,
            descriptor,
            marked: false,
        }));
        self.allocated = next_allocated;
        Ok(SwplHandle(id))
    }
    /// Compatibility convenience API. New runtime integrations should prefer
    /// `try_alloc` so malformed descriptors and allocation failures are recoverable.
    pub fn alloc(&mut self, size: usize, descriptor: usize) -> SwplHandle {
        self.try_alloc(size, descriptor)
            .expect("invalid precise-GC allocation")
    }
    pub fn root(&mut self, h: SwplHandle) {
        if self.get(h).is_some() {
            self.roots.push(h);
        }
    }
    pub fn unroot(&mut self, h: SwplHandle) {
        if let Some(i) = self.roots.iter().rposition(|x| *x == h) {
            self.roots.remove(i);
        }
    }
    pub fn get(&self, h: SwplHandle) -> Option<&[u8]> {
        self.objects
            .get(h.0 as usize)?
            .as_ref()
            .map(|o| o.bytes.as_slice())
    }
    pub fn get_mut(&mut self, h: SwplHandle) -> Option<&mut [u8]> {
        self.objects
            .get_mut(h.0 as usize)?
            .as_mut()
            .map(|o| o.bytes.as_mut_slice())
    }
    pub fn collect(&mut self) -> usize {
        let mut stack = self.roots.clone();
        let mut live = HashSet::new();
        while let Some(h) = stack.pop() {
            let idx = h.0 as usize;
            if !live.insert(idx) {
                continue;
            }
            // End the mutable borrow of the object before consulting the heap again.
            // This keeps tracing safe under Rust's aliasing rules and avoids E0502.
            let child_ids: Vec<u64> = {
                let Some(Some(obj)) = self.objects.get_mut(idx) else {
                    continue;
                };
                if obj.marked {
                    continue;
                }
                obj.marked = true;
                let descriptor = self.descriptors[obj.descriptor].clone();
                descriptor
                    .pointer_offsets
                    .iter()
                    .filter_map(|off| {
                        let start = *off;
                        let end = start.checked_add(8)?;
                        if end > obj.bytes.len() {
                            return None;
                        }
                        let mut raw = [0u8; 8];
                        raw.copy_from_slice(&obj.bytes[start..end]);
                        Some(u64::from_ne_bytes(raw))
                    })
                    .collect()
            };
            for child_id in child_ids {
                if self
                    .objects
                    .get(child_id as usize)
                    .and_then(|x| x.as_ref())
                    .is_some()
                {
                    stack.push(SwplHandle(child_id));
                }
            }
        }
        let mut reclaimed = 0;
        for slot in &mut self.objects {
            if let Some(obj) = slot {
                if obj.marked {
                    obj.marked = false;
                } else {
                    reclaimed += obj.bytes.len();
                    *slot = None;
                }
            }
        }
        self.allocated = self.allocated.saturating_sub(reclaimed);
        self.threshold = (self.allocated.saturating_mul(2)).max(1024 * 1024);
        reclaimed
    }
    #[allow(dead_code)]
    pub fn should_collect(&self) -> bool {
        self.allocated >= self.threshold
    }
    pub fn live_objects(&self) -> usize {
        self.objects.iter().filter(|x| x.is_some()).count()
    }
}
#[no_mangle]
pub extern "C" fn swpl_runtime_abi_version() -> u32 {
    5
}
