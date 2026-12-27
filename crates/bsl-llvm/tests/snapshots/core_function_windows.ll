define dso_local i32 @bsl_fn_m0_f1(ptr %rt, ptr %args, i32 %argc, ptr %out) {
entry:
  %slots = alloca [6 x %bsl.Value], align 8
  %bsl.retval = alloca %bsl.Value, align 8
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
  call void @bsl_frame_push(ptr %rt, ptr %slots, ptr @bsl.frame.m0.f1)
  %argc.too_many = icmp ugt i32 %argc, 2
  br i1 %argc.too_many, label %bsl.bind.too_many, label %bsl.bind.0
bsl.bind.too_many:
  %st.6 = call i32 @bsl_raise_message(ptr %rt, ptr @bsl.str.m0.0, i32 69)
  switch i32 %st.6, label %bsl.exit.internal [ i32 1, label %bsl.exit.bsl ]
bsl.bind.0:
  %has.7 = icmp ugt i32 %argc, 0
  br i1 %has.7, label %bsl.bind.0.present, label %bsl.bind.0.missing
bsl.bind.0.present:
  %argp.8 = getelementptr inbounds %bsl.Value, ptr %args, i64 0
  %argv.9 = load %bsl.Value, ptr %argp.8, align 8
  %tag.10 = extractvalue %bsl.Value %argv.9, 0
  %omitted.11 = icmp eq i8 %tag.10, 10
  br i1 %omitted.11, label %bsl.bind.0.omitted, label %bsl.bind.0.value
bsl.bind.0.omitted:
  %slotp.12 = getelementptr inbounds %bsl.Value, ptr %slots, i64 0
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.12, align 8
  br label %bsl.bind.1
bsl.bind.0.missing:
  %st.13 = call i32 @bsl_raise_message(ptr %rt, ptr @bsl.str.m0.1, i32 68)
  switch i32 %st.13, label %bsl.exit.internal [ i32 1, label %bsl.exit.bsl ]
bsl.bind.0.value:
  %slotp.14 = getelementptr inbounds %bsl.Value, ptr %slots, i64 0
  store %bsl.Value %argv.9, ptr %slotp.14, align 8
  br label %bsl.bind.1
bsl.bind.1:
  %has.15 = icmp ugt i32 %argc, 1
  br i1 %has.15, label %bsl.bind.1.present, label %bsl.bind.1.missing
bsl.bind.1.present:
  %argp.16 = getelementptr inbounds %bsl.Value, ptr %args, i64 1
  %argv.17 = load %bsl.Value, ptr %argp.16, align 8
  %tag.18 = extractvalue %bsl.Value %argv.17, 0
  %omitted.19 = icmp eq i8 %tag.18, 10
  br i1 %omitted.19, label %bsl.bind.1.omitted, label %bsl.bind.1.value
bsl.bind.1.omitted:
  br label %bsl.bind.1.default
bsl.bind.1.missing:
  br label %bsl.bind.1.default
bsl.bind.1.value:
  %slotp.20 = getelementptr inbounds %bsl.Value, ptr %slots, i64 1
  store %bsl.Value %argv.17, ptr %slotp.20, align 8
  br label %air.b0
bsl.bind.1.default:
  %slotp.21 = getelementptr inbounds %bsl.Value, ptr %slots, i64 1
  %st.22 = call i32 @bsl_fn_m0_f2(ptr %rt, ptr null, i32 0, ptr %slotp.21)
  switch i32 %st.22, label %bsl.exit.internal [ i32 0, label %air.cont.0 i32 1, label %bsl.exit.bsl ]
air.cont.0:
  call void @bsl_safepoint(ptr %rt)
  br label %air.b0
air.b0:
  call void @bsl_safepoint(ptr %rt)
  %slotp.23 = getelementptr inbounds %bsl.Value, ptr %slots, i64 2
  %st.24 = call i32 @bsl_local_get(ptr %rt, ptr %slots, i32 0, ptr %slotp.23)
  switch i32 %st.24, label %bsl.exit.internal [ i32 0, label %air.cont.1 i32 1, label %bsl.exit.bsl ]
air.cont.1:
  call void @bsl_safepoint(ptr %rt)
  %slotp.25 = getelementptr inbounds %bsl.Value, ptr %slots, i64 3
  %st.26 = call i32 @bsl_local_get(ptr %rt, ptr %slots, i32 1, ptr %slotp.25)
  switch i32 %st.26, label %bsl.exit.internal [ i32 0, label %air.cont.2 i32 1, label %bsl.exit.bsl ]
air.cont.2:
  call void @bsl_safepoint(ptr %rt)
  %slotp.27 = getelementptr inbounds %bsl.Value, ptr %slots, i64 2
  %slotp.28 = getelementptr inbounds %bsl.Value, ptr %slots, i64 3
  %slotp.29 = getelementptr inbounds %bsl.Value, ptr %slots, i64 4
  %st.30 = call i32 @bsl_binary(ptr %rt, i32 0, ptr %slotp.27, ptr %slotp.28, ptr %slotp.29)
  switch i32 %st.30, label %bsl.exit.internal [ i32 0, label %air.cont.3 i32 1, label %bsl.exit.bsl ]
air.cont.3:
  call void @bsl_safepoint(ptr %rt)
  %slotp.31 = getelementptr inbounds %bsl.Value, ptr %slots, i64 4
  %st.32 = call i32 @bsl_global_set(ptr %rt, i32 0, i32 0, ptr %slotp.31)
  switch i32 %st.32, label %bsl.exit.internal [ i32 0, label %air.cont.4 i32 1, label %bsl.exit.bsl ]
air.cont.4:
  call void @bsl_safepoint(ptr %rt)
  %slotp.33 = getelementptr inbounds %bsl.Value, ptr %slots, i64 5
  %st.34 = call i32 @bsl_global_get(ptr %rt, i32 0, i32 0, ptr %slotp.33)
  switch i32 %st.34, label %bsl.exit.internal [ i32 0, label %air.cont.5 i32 1, label %bsl.exit.bsl ]
air.cont.5:
  call void @bsl_safepoint(ptr %rt)
  %slotp.35 = getelementptr inbounds %bsl.Value, ptr %slots, i64 5
  %retv.36 = load %bsl.Value, ptr %slotp.35, align 8
  store %bsl.Value %retv.36, ptr %bsl.retval, align 8
  br label %bsl.exit.ok
bsl.exit.ok:
  call void @bsl_safepoint(ptr %rt)
  %outnull.37 = icmp eq ptr %out, null
  br i1 %outnull.37, label %bsl.exit.ok.ret, label %bsl.exit.ok.write
bsl.exit.ok.write:
  %ret.38 = load %bsl.Value, ptr %bsl.retval, align 8
  store %bsl.Value %ret.38, ptr %out, align 8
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
