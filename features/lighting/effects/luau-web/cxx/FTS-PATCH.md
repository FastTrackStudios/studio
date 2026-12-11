# cxx/: what is vendored here

From LLVM 18.1.8 (`libcxx-src-18.1.8`, Apache-2.0 WITH LLVM-exception,
LICENSE.TXT):

- `libcxxabi/src/`: the C++ exception runtime's files, with no threads
  (cxa_exception, cxa_personality, cxa_handlers, cxa_default_handlers,
  abort_message, private_typeinfo, stdlib_typeinfo, stdlib_exception,
  cxa_exception_storage, fallback_malloc, cxa_aux_runtime, cxa_virtual,
  cxa_vector, cxa_guard) and the private headers they include.
- `libcxxabi/include/`: `cxxabi.h`, `__cxxabi_config.h`.
- `libcxx/src/include/atomic_support.h`.

One change, in `libcxxabi/src/cxa_exception.cpp`: on wasm a thrown
object's destructor returns its argument (`void *(*)(void *)`, as
`cxa_exception.h` declares it), while libc++'s `exception_ptr.h` declares
`__cxa_init_primary_exception` with `void (*)(void *)`. The two places that
pass it between them cast; the function is the same.

`unwind_wasm.c` is ours: the few calls of libunwind's `Unwind-wasm.c`
that the personality makes (wasm has no two-phase unwinding: the throw is
the `throw` instruction).
