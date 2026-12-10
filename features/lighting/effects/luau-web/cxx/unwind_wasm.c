// Wasm exception handling's unwinder: what libunwind's Unwind-wasm.c gives
// (LLVM), for libc++abi's personality on wasm32-unknown-unknown. Wasm has no
// two-phase unwinding: the throw is the `throw` instruction, and a landing
// pad asks the personality whether it catches.
#include <stdint.h>
#include <stddef.h>
#include <unwind.h>

struct _Unwind_LandingPadContext {
  uintptr_t lpad_index; // set by the landing pad: its index in the call-site table
  uintptr_t lsda;       // set by the landing pad: the function's LSDA
  uintptr_t selector;   // set by the personality: the matching catch's selector
};

// Read and written by compiler-generated landing pads.
struct _Unwind_LandingPadContext __wasm_lpad_context;

extern _Unwind_Reason_Code __gxx_personality_wasm0(int, _Unwind_Action, uint64_t, struct _Unwind_Exception *, struct _Unwind_Context *);

_Unwind_Reason_Code _Unwind_CallPersonality(void *exception_ptr) {
  struct _Unwind_Exception *exception_object = (struct _Unwind_Exception *)exception_ptr;
  __wasm_lpad_context.selector = 0;
  return __gxx_personality_wasm0(1, _UA_SEARCH_PHASE, exception_object->exception_class, exception_object,
                                 (struct _Unwind_Context *)&__wasm_lpad_context);
}

_Unwind_Reason_Code _Unwind_RaiseException(struct _Unwind_Exception *exception_object) {
  // Tag 0: C++ exceptions.
  __builtin_wasm_throw(0, exception_object);
}

void _Unwind_DeleteException(struct _Unwind_Exception *exception_object) {
  if (exception_object->exception_cleanup != NULL)
    (*exception_object->exception_cleanup)(_URC_FOREIGN_EXCEPTION_CAUGHT, exception_object);
}

void _Unwind_SetGR(struct _Unwind_Context *context, int index, _Unwind_Word value) {
  // Only the selector register is written.
  if (index != 1) return;
  ((struct _Unwind_LandingPadContext *)context)->selector = value;
}

_Unwind_Word _Unwind_GetIP(struct _Unwind_Context *context) {
  // The personality reads the call site as (ip - 1); wasm's call-site table
  // is indexed by landing pad, from 1.
  return ((struct _Unwind_LandingPadContext *)context)->lpad_index + 2;
}

void _Unwind_SetIP(struct _Unwind_Context *context, _Unwind_Word value) { (void)context; (void)value; }

void *_Unwind_GetLanguageSpecificData(struct _Unwind_Context *context) {
  return (void *)((struct _Unwind_LandingPadContext *)context)->lsda;
}

_Unwind_Ptr _Unwind_GetRegionStart(struct _Unwind_Context *context) { (void)context; return 0; }

// Set by a constructor of this object's: whether the module's constructors
// have run (luau_web::ready reads it). Bevy's reflection runs them once
// itself (bevy_reflect's auto-register on wasm); running them again runs
// Luau's twice, which loops.
int luau_web_constructed = 0;

__attribute__((constructor)) static void luau_web_mark_constructed(void) { luau_web_constructed = 1; }
