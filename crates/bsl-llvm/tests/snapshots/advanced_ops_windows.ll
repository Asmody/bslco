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
@bsl.str.m0.1 = private unnamed_addr constant [19 x i8] c"\D0\A1\D1\82\D1\80\D1\83\D0\BA\D1\82\D1\83\D1\80\D0\B0\00", align 1
@bsl.str.m0.2 = private unnamed_addr constant [2 x i8] c"1\00", align 1
@bsl.str.m0.3 = private unnamed_addr constant [9 x i8] c"\D0\9F\D0\BE\D0\BB\D0\B5\00", align 1
@bsl.str.m0.4 = private unnamed_addr constant [17 x i8] c"\D0\A1\D0\B2\D0\BE\D0\B9\D1\81\D1\82\D0\B2\D0\BE\00", align 1
@bsl.str.m0.5 = private unnamed_addr constant [13 x i8] c"\D0\9C\D0\B0\D1\81\D1\81\D0\B8\D0\B2\00", align 1
@bsl.frame.m0.f0 = private unnamed_addr constant %bsl.FrameDesc { i32 11, i32 0 }, align 4

define dso_local i32 @bsl_fn_m0_f0(ptr %rt, ptr %args, i32 %argc, ptr %out) {
entry:
  %slots = alloca [11 x %bsl.Value], align 8
  %bsl.retval = alloca %bsl.Value, align 8
  %bsl.scratch = alloca %bsl.Value, align 8
  %bsl.args = alloca [2 x %bsl.Value], align 8
  %slotp.0 = getelementptr inbounds %bsl.Value, ptr %slots, i64 0
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.0, align 8
  %slotp.1 = getelementptr inbounds %bsl.Value, ptr %slots, i64 1
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.1, align 8
  %slotp.2 = getelementptr inbounds %bsl.Value, ptr %slots, i64 2
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.2, align 8
  %slotp.3 = getelementptr inbounds %bsl.Value, ptr %slots, i64 3
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.3, align 8
  %slotp.4 = getelementptr inbounds %bsl.Value, ptr %slots, i64 4
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.4, align 8
  %slotp.5 = getelementptr inbounds %bsl.Value, ptr %slots, i64 5
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.5, align 8
  %slotp.6 = getelementptr inbounds %bsl.Value, ptr %slots, i64 6
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.6, align 8
  %slotp.7 = getelementptr inbounds %bsl.Value, ptr %slots, i64 7
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.7, align 8
  %slotp.8 = getelementptr inbounds %bsl.Value, ptr %slots, i64 8
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.8, align 8
  %slotp.9 = getelementptr inbounds %bsl.Value, ptr %slots, i64 9
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.9, align 8
  %slotp.10 = getelementptr inbounds %bsl.Value, ptr %slots, i64 10
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.10, align 8
  %st.11 = call i32 @bsl_frame_push(ptr %rt, ptr %slots, ptr @bsl.frame.m0.f0)
  switch i32 %st.11, label %bsl.exit.internal [ i32 0, label %air.cont.0 i32 1, label %bsl.exit.bsl ]
air.cont.0:
  %argc.too_many = icmp ugt i32 %argc, 0
  br i1 %argc.too_many, label %bsl.bind.too_many, label %air.b0
bsl.bind.too_many:
  %st.12 = call i32 @bsl_raise_message(ptr %rt, ptr @bsl.str.m0.0, i32 69)
  switch i32 %st.12, label %bsl.exit.internal [ i32 1, label %bsl.exit.bsl ]
air.b0:
  %slotp.13 = getelementptr inbounds %bsl.Value, ptr %slots, i64 0
  %st.14 = call i32 @bsl_new(ptr %rt, ptr @bsl.str.m0.1, i32 18, ptr null, i32 0, ptr %slotp.13)
  switch i32 %st.14, label %bsl.exit.internal [ i32 0, label %air.cont.1 i32 1, label %bsl.exit.bsl ]
air.cont.1:
  call void @bsl_safepoint(ptr %rt)
  %slotp.15 = getelementptr inbounds %bsl.Value, ptr %slots, i64 1
  store %bsl.Value { i8 3, [7 x i8] zeroinitializer, i64 1 }, ptr %slotp.15, align 8
  %slotp.16 = getelementptr inbounds %bsl.Value, ptr %slots, i64 2
  %slotp.17 = getelementptr inbounds %bsl.Value, ptr %slots, i64 0
  %st.18 = call i32 @bsl_member_get(ptr %rt, ptr %slotp.17, ptr @bsl.str.m0.3, i32 8, ptr %slotp.16)
  switch i32 %st.18, label %bsl.exit.internal [ i32 0, label %air.cont.2 i32 1, label %bsl.exit.bsl ]
air.cont.2:
  %slotp.19 = getelementptr inbounds %bsl.Value, ptr %slots, i64 0
  %slotp.20 = getelementptr inbounds %bsl.Value, ptr %slots, i64 1
  %st.21 = call i32 @bsl_member_set(ptr %rt, ptr %slotp.19, ptr @bsl.str.m0.3, i32 8, ptr %slotp.20)
  switch i32 %st.21, label %bsl.exit.internal [ i32 0, label %air.cont.3 i32 1, label %bsl.exit.bsl ]
air.cont.3:
  %slotp.22 = getelementptr inbounds %bsl.Value, ptr %slots, i64 3
  %slotp.23 = getelementptr inbounds %bsl.Value, ptr %slots, i64 0
  %slotp.24 = getelementptr inbounds %bsl.Value, ptr %slots, i64 1
  %st.25 = call i32 @bsl_index_get(ptr %rt, ptr %slotp.23, ptr %slotp.24, ptr %slotp.22)
  switch i32 %st.25, label %bsl.exit.internal [ i32 0, label %air.cont.4 i32 1, label %bsl.exit.bsl ]
air.cont.4:
  %slotp.26 = getelementptr inbounds %bsl.Value, ptr %slots, i64 0
  %slotp.27 = getelementptr inbounds %bsl.Value, ptr %slots, i64 1
  %slotp.28 = getelementptr inbounds %bsl.Value, ptr %slots, i64 3
  %st.29 = call i32 @bsl_index_set(ptr %rt, ptr %slotp.26, ptr %slotp.27, ptr %slotp.28)
  switch i32 %st.29, label %bsl.exit.internal [ i32 0, label %air.cont.5 i32 1, label %bsl.exit.bsl ]
air.cont.5:
  %slotp.30 = getelementptr inbounds %bsl.Value, ptr %slots, i64 4
  %st.31 = call i32 @bsl_global_property(ptr %rt, ptr @bsl.str.m0.4, i32 16, ptr %slotp.30)
  switch i32 %st.31, label %bsl.exit.internal [ i32 0, label %air.cont.6 i32 1, label %bsl.exit.bsl ]
air.cont.6:
  %slotp.32 = getelementptr inbounds %bsl.Value, ptr %slots, i64 0
  %argval.33 = load %bsl.Value, ptr %slotp.32, align 8
  %argp.34 = getelementptr inbounds %bsl.Value, ptr %bsl.args, i64 0
  store %bsl.Value %argval.33, ptr %argp.34, align 8
  %slotp.35 = getelementptr inbounds %bsl.Value, ptr %slots, i64 1
  %argval.36 = load %bsl.Value, ptr %slotp.35, align 8
  %argp.37 = getelementptr inbounds %bsl.Value, ptr %bsl.args, i64 1
  store %bsl.Value %argval.36, ptr %argp.37, align 8
  %slotp.38 = getelementptr inbounds %bsl.Value, ptr %slots, i64 5
  %st.39 = call i32 @bsl_new(ptr %rt, ptr @bsl.str.m0.5, i32 12, ptr %bsl.args, i32 2, ptr %slotp.38)
  switch i32 %st.39, label %bsl.exit.internal [ i32 0, label %air.cont.7 i32 1, label %bsl.exit.bsl ]
air.cont.7:
  call void @bsl_safepoint(ptr %rt)
  %slotp.40 = getelementptr inbounds %bsl.Value, ptr %slots, i64 6
  %st.41 = call i32 @bsl_new(ptr %rt, ptr @bsl.str.m0.1, i32 18, ptr null, i32 0, ptr %slotp.40)
  switch i32 %st.41, label %bsl.exit.internal [ i32 0, label %air.cont.8 i32 1, label %bsl.exit.bsl ]
air.cont.8:
  call void @bsl_safepoint(ptr %rt)
  %slotp.42 = getelementptr inbounds %bsl.Value, ptr %slots, i64 7
  %slotp.43 = getelementptr inbounds %bsl.Value, ptr %slots, i64 5
  %st.44 = call i32 @bsl_iterator_create(ptr %rt, ptr %slotp.43, ptr %slotp.42)
  switch i32 %st.44, label %bsl.exit.internal [ i32 0, label %air.cont.9 i32 1, label %bsl.exit.bsl ]
air.cont.9:
  %slotp.45 = getelementptr inbounds %bsl.Value, ptr %slots, i64 8
  %slotp.46 = getelementptr inbounds %bsl.Value, ptr %slots, i64 9
  %slotp.47 = getelementptr inbounds %bsl.Value, ptr %slots, i64 7
  %st.48 = call i32 @bsl_iterator_next(ptr %rt, ptr %slotp.47, ptr %slotp.45, ptr %slotp.46)
  switch i32 %st.48, label %bsl.exit.internal [ i32 0, label %air.cont.10 i32 1, label %bsl.exit.bsl ]
air.cont.10:
  %slotp.49 = getelementptr inbounds %bsl.Value, ptr %slots, i64 7
  %st.50 = call i32 @bsl_iterator_close(ptr %rt, ptr %slotp.49)
  switch i32 %st.50, label %bsl.exit.internal [ i32 0, label %air.cont.11 i32 1, label %bsl.exit.bsl ]
air.cont.11:
  %slotp.51 = getelementptr inbounds %bsl.Value, ptr %slots, i64 0
  %slotp.52 = getelementptr inbounds %bsl.Value, ptr %slots, i64 1
  %argval.53 = load %bsl.Value, ptr %slotp.52, align 8
  %argp.54 = getelementptr inbounds %bsl.Value, ptr %bsl.args, i64 0
  store %bsl.Value %argval.53, ptr %argp.54, align 8
  %slotp.55 = getelementptr inbounds %bsl.Value, ptr %slots, i64 3
  %argval.56 = load %bsl.Value, ptr %slotp.55, align 8
  %argp.57 = getelementptr inbounds %bsl.Value, ptr %bsl.args, i64 1
  store %bsl.Value %argval.56, ptr %argp.57, align 8
  %slotp.58 = getelementptr inbounds %bsl.Value, ptr %slots, i64 10
  %st.59 = call i32 @bsl_call_dynamic(ptr %rt, ptr %slotp.51, ptr %bsl.args, i32 2, ptr %slotp.58)
  switch i32 %st.59, label %bsl.exit.internal [ i32 0, label %air.cont.12 i32 1, label %bsl.exit.bsl ]
air.cont.12:
  call void @bsl_safepoint(ptr %rt)
  %slotp.60 = getelementptr inbounds %bsl.Value, ptr %slots, i64 1
  %st.61 = call i32 @bsl_call_dynamic(ptr %rt, ptr %slotp.60, ptr null, i32 0, ptr %bsl.scratch)
  switch i32 %st.61, label %bsl.exit.internal [ i32 0, label %air.cont.13 i32 1, label %bsl.exit.bsl ]
air.cont.13:
  call void @bsl_safepoint(ptr %rt)
  %slotp.62 = getelementptr inbounds %bsl.Value, ptr %slots, i64 10
  %retv.63 = load %bsl.Value, ptr %slotp.62, align 8
  store %bsl.Value %retv.63, ptr %bsl.retval, align 8
  br label %bsl.exit.ok
bsl.exit.ok:
  call void @bsl_safepoint(ptr %rt)
  %outnull.64 = icmp eq ptr %out, null
  br i1 %outnull.64, label %bsl.exit.ok.ret, label %bsl.exit.ok.write
bsl.exit.ok.write:
  %ret.65 = load %bsl.Value, ptr %bsl.retval, align 8
  store %bsl.Value %ret.65, ptr %out, align 8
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
