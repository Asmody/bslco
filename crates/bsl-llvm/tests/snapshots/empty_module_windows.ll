; bsl-llvm M4a core module
; module: main (id 0)
source_filename = "module_0"
target triple = "x86_64-pc-windows-msvc"

%bsl.Value = type { i8, [7 x i8], i64 }
%bsl.FrameDesc = type { i32, i32 }

; runtime helpers (bsl-abi manifest)
declare ptr @bsl_rt_new(i32)
declare void @bsl_rt_free(ptr)
declare i32 @bsl_rt_register_module(ptr, i32, i32, ptr)
declare i32 @bsl_ensure_module(ptr, i32)
declare void @bsl_rt_flush_output(ptr)
declare void @bsl_rt_print_exception(ptr)
declare i32 @bsl_rt_set_script_path(ptr, ptr, i32)
declare i32 @bsl_run_test_module(ptr, ptr, i32)
declare i32 @bsl_frame_push(ptr, ptr, ptr)
declare void @bsl_frame_pop(ptr)
declare void @bsl_safepoint(ptr)
declare i32 @bsl_local_get(ptr, ptr, i32, ptr)
declare i32 @bsl_local_set(ptr, ptr, i32, ptr)
declare i32 @bsl_global_get(ptr, i32, i32, ptr)
declare i32 @bsl_global_set(ptr, i32, i32, ptr)
declare i32 @bsl_ref_make_local(ptr, ptr, i32, ptr)
declare i32 @bsl_ref_make_global(ptr, i32, i32, ptr)
declare i32 @bsl_ref_make_member(ptr, ptr, ptr, i32, ptr)
declare i32 @bsl_ref_make_index(ptr, ptr, ptr, ptr)
declare i32 @bsl_ref_get(ptr, ptr, ptr)
declare i32 @bsl_ref_set(ptr, ptr, ptr)
declare i32 @bsl_const_string(ptr, ptr, i32, ptr)
declare i32 @bsl_const_number(ptr, ptr, i32, ptr)
declare i32 @bsl_const_date(ptr, ptr, i32, ptr)
declare i32 @bsl_unary(ptr, i32, ptr, ptr)
declare i32 @bsl_binary(ptr, i32, ptr, ptr, ptr)
declare i32 @bsl_to_bool(ptr, ptr, ptr)
declare i32 @bsl_condition(ptr, ptr, ptr)
declare i32 @bsl_new(ptr, ptr, i32, ptr, i32, ptr)
declare i32 @bsl_member_get(ptr, ptr, ptr, i32, ptr)
declare i32 @bsl_member_set(ptr, ptr, ptr, i32, ptr)
declare i32 @bsl_index_get(ptr, ptr, ptr, ptr)
declare i32 @bsl_index_set(ptr, ptr, ptr, ptr)
declare i32 @bsl_iterator_create(ptr, ptr, ptr)
declare i32 @bsl_iterator_next(ptr, ptr, ptr, ptr)
declare i32 @bsl_iterator_close(ptr, ptr)
declare i32 @bsl_global_property(ptr, ptr, i32, ptr)
declare i32 @bsl_call_builtin(ptr, ptr, i32, ptr, i32, ptr)
declare i32 @bsl_call_dynamic(ptr, ptr, ptr, i32, ptr)
declare i32 @bsl_raise_value(ptr, ptr)
declare i32 @bsl_raise_value_at(ptr, ptr, ptr, i32, i32, ptr, i32)
declare i32 @bsl_raise_message(ptr, ptr, i32)
declare i32 @bsl_raise_current(ptr)
declare i32 @bsl_catch_exception(ptr, ptr)
declare void @bsl_end_try(ptr)
declare void @bsl_current_exception_value(ptr, ptr)
declare i32 @bsl_fail_internal(ptr, ptr, i32)

; module constants
@bsl.str.m0.0 = private unnamed_addr constant [70 x i8] c"\D0\A1\D0\BB\D0\B8\D1\88\D0\BA\D0\BE\D0\BC \D0\BC\D0\BD\D0\BE\D0\B3\D0\BE \D1\84\D0\B0\D0\BA\D1\82\D0\B8\D1\87\D0\B5\D1\81\D0\BA\D0\B8\D1\85 \D0\BF\D0\B0\D1\80\D0\B0\D0\BC\D0\B5\D1\82\D1\80\D0\BE\D0\B2\00", align 1
@bsl.frame.m0.f0 = private unnamed_addr constant %bsl.FrameDesc { i32 0, i32 0 }, align 4

define dso_local i32 @bsl_fn_m0_f0(ptr %rt, ptr %args, i32 %argc, ptr %out) {
entry:
  %slots = alloca [1 x %bsl.Value], align 8
  %bsl.retval = alloca %bsl.Value, align 8
  %slotp.0 = getelementptr inbounds %bsl.Value, ptr %slots, i64 0
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.0, align 8
  %st.1 = call i32 @bsl_frame_push(ptr %rt, ptr %slots, ptr @bsl.frame.m0.f0)
  switch i32 %st.1, label %bsl.exit.internal [ i32 0, label %air.cont.0 i32 1, label %bsl.exit.bsl ]
air.cont.0:
  %argc.too_many = icmp ugt i32 %argc, 0
  br i1 %argc.too_many, label %bsl.bind.too_many, label %air.b0
bsl.bind.too_many:
  %st.2 = call i32 @bsl_raise_message(ptr %rt, ptr @bsl.str.m0.0, i32 69)
  switch i32 %st.2, label %bsl.exit.internal [ i32 1, label %bsl.exit.bsl ]
air.b0:
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %bsl.retval, align 8
  br label %bsl.exit.ok
bsl.exit.ok:
  call void @bsl_safepoint(ptr %rt)
  %outnull.3 = icmp eq ptr %out, null
  br i1 %outnull.3, label %bsl.exit.ok.ret, label %bsl.exit.ok.write
bsl.exit.ok.write:
  %ret.4 = load %bsl.Value, ptr %bsl.retval, align 8
  store %bsl.Value %ret.4, ptr %out, align 8
  br label %bsl.exit.ok.ret
bsl.exit.ok.ret:
  call void @bsl_frame_pop(ptr %rt)
  ret i32 0
bsl.exit.bsl:
  call void @bsl_safepoint(ptr %rt)
  call void @bsl_frame_pop(ptr %rt)
  ret i32 1
bsl.exit.internal:
  call void @bsl_safepoint(ptr %rt)
  call void @bsl_frame_pop(ptr %rt)
  ret i32 2
}
