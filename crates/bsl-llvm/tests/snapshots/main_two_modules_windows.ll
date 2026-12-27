; bsl-llvm M4a generated main
source_filename = "main"
target triple = "x86_64-pc-windows-msvc"

; runtime helpers (bsl-abi manifest)
declare ptr @bsl_rt_new(i32)
declare void @bsl_rt_free(ptr)
declare i32 @bsl_rt_register_module(ptr, i32, i32, ptr)
declare i32 @bsl_ensure_module(ptr, i32)
declare void @bsl_rt_flush_output(ptr)
declare void @bsl_rt_print_exception(ptr)

; module entry functions
declare i32 @bsl_fn_m0_f0(ptr, ptr, i32, ptr)
declare i32 @bsl_fn_m1_f0(ptr, ptr, i32, ptr)

define i32 @main() {
entry:
  %rt = call ptr @bsl_rt_new(i32 2)
  %rt.null = icmp eq ptr %rt, null
  br i1 %rt.null, label %main.no_rt, label %main.register.0
main.register.0:
  %st.reg.0 = call i32 @bsl_rt_register_module(ptr %rt, i32 0, i32 0, ptr @bsl_fn_m0_f0)
  switch i32 %st.reg.0, label %main.exit.internal [ i32 0, label %main.register.1 ]
main.register.1:
  %st.reg.1 = call i32 @bsl_rt_register_module(ptr %rt, i32 1, i32 0, ptr @bsl_fn_m1_f0)
  switch i32 %st.reg.1, label %main.exit.internal [ i32 0, label %main.ensure.0 ]
main.ensure.0:
  %st.ensure.0 = call i32 @bsl_ensure_module(ptr %rt, i32 0)
  switch i32 %st.ensure.0, label %main.exit.internal [ i32 0, label %main.ensure.1 i32 1, label %main.exit.bsl ]
main.ensure.1:
  %st.ensure.1 = call i32 @bsl_ensure_module(ptr %rt, i32 1)
  switch i32 %st.ensure.1, label %main.exit.internal [ i32 0, label %main.success i32 1, label %main.exit.bsl ]
main.success:
  call void @bsl_rt_flush_output(ptr %rt)
  call void @bsl_rt_free(ptr %rt)
  ret i32 0
main.no_rt:
  ret i32 2
main.exit.bsl:
  call void @bsl_rt_print_exception(ptr %rt)
  call void @bsl_rt_flush_output(ptr %rt)
  call void @bsl_rt_free(ptr %rt)
  ret i32 1
main.exit.internal:
  call void @bsl_rt_print_exception(ptr %rt)
  call void @bsl_rt_flush_output(ptr %rt)
  call void @bsl_rt_free(ptr %rt)
  ret i32 2
}
