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
  %st.6 = call i32 @bsl_frame_push(ptr %rt, ptr %slots, ptr @bsl.frame.m0.f1)
  switch i32 %st.6, label %bsl.exit.internal [ i32 0, label %air.cont.0 i32 1, label %bsl.exit.bsl ]
air.cont.0:
  %argc.too_many = icmp ugt i32 %argc, 2
  br i1 %argc.too_many, label %bsl.bind.too_many, label %bsl.bind.0
bsl.bind.too_many:
  %st.7 = call i32 @bsl_raise_message(ptr %rt, ptr @bsl.str.m0.0, i32 69)
  switch i32 %st.7, label %bsl.exit.internal [ i32 1, label %bsl.exit.bsl ]
bsl.bind.0:
  %has.8 = icmp ugt i32 %argc, 0
  br i1 %has.8, label %bsl.bind.0.present, label %bsl.bind.0.missing
bsl.bind.0.present:
  %argp.9 = getelementptr inbounds %bsl.Value, ptr %args, i64 0
  %argv.10 = load %bsl.Value, ptr %argp.9, align 8
  %tag.11 = extractvalue %bsl.Value %argv.10, 0
  %omitted.12 = icmp eq i8 %tag.11, 10
  br i1 %omitted.12, label %bsl.bind.0.omitted, label %bsl.bind.0.value
bsl.bind.0.omitted:
  %slotp.13 = getelementptr inbounds %bsl.Value, ptr %slots, i64 0
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.13, align 8
  br label %bsl.bind.1
bsl.bind.0.missing:
  %st.14 = call i32 @bsl_raise_message(ptr %rt, ptr @bsl.str.m0.1, i32 68)
  switch i32 %st.14, label %bsl.exit.internal [ i32 1, label %bsl.exit.bsl ]
bsl.bind.0.value:
  %slotp.15 = getelementptr inbounds %bsl.Value, ptr %slots, i64 0
  store %bsl.Value %argv.10, ptr %slotp.15, align 8
  br label %bsl.bind.1
bsl.bind.1:
  %has.16 = icmp ugt i32 %argc, 1
  br i1 %has.16, label %bsl.bind.1.present, label %bsl.bind.1.missing
bsl.bind.1.present:
  %argp.17 = getelementptr inbounds %bsl.Value, ptr %args, i64 1
  %argv.18 = load %bsl.Value, ptr %argp.17, align 8
  %tag.19 = extractvalue %bsl.Value %argv.18, 0
  %omitted.20 = icmp eq i8 %tag.19, 10
  br i1 %omitted.20, label %bsl.bind.1.omitted, label %bsl.bind.1.value
bsl.bind.1.omitted:
  br label %bsl.bind.1.default
bsl.bind.1.missing:
  br label %bsl.bind.1.default
bsl.bind.1.value:
  %slotp.21 = getelementptr inbounds %bsl.Value, ptr %slots, i64 1
  store %bsl.Value %argv.18, ptr %slotp.21, align 8
  br label %air.b0
bsl.bind.1.default:
  %slotp.22 = getelementptr inbounds %bsl.Value, ptr %slots, i64 1
  %st.23 = call i32 @bsl_fn_m0_f2(ptr %rt, ptr null, i32 0, ptr %slotp.22)
  switch i32 %st.23, label %bsl.exit.internal [ i32 0, label %air.cont.1 i32 1, label %bsl.exit.bsl ]
air.cont.1:
  br label %air.b0
air.b0:
  %slotp.24 = getelementptr inbounds %bsl.Value, ptr %slots, i64 2
  %slotp.25 = getelementptr inbounds %bsl.Value, ptr %slots, i64 0
  %slotv.26 = load %bsl.Value, ptr %slotp.25, align 8
  %tag.27 = extractvalue %bsl.Value %slotv.26, 0
  %isref.28 = icmp eq i8 %tag.27, 9
  br i1 %isref.28, label %bsl.loc.get.slow.3, label %bsl.loc.get.fast.2
bsl.loc.get.fast.2:
  store %bsl.Value %slotv.26, ptr %slotp.24, align 8
  br label %bsl.loc.get.join.4
bsl.loc.get.slow.3:
  %st.29 = call i32 @bsl_local_get(ptr %rt, ptr %slots, i32 0, ptr %slotp.24)
  switch i32 %st.29, label %bsl.exit.internal [ i32 0, label %air.cont.5 i32 1, label %bsl.exit.bsl ]
air.cont.5:
  br label %bsl.loc.get.join.4
bsl.loc.get.join.4:
  %slotp.30 = getelementptr inbounds %bsl.Value, ptr %slots, i64 3
  %slotp.31 = getelementptr inbounds %bsl.Value, ptr %slots, i64 1
  %slotv.32 = load %bsl.Value, ptr %slotp.31, align 8
  %tag.33 = extractvalue %bsl.Value %slotv.32, 0
  %isref.34 = icmp eq i8 %tag.33, 9
  br i1 %isref.34, label %bsl.loc.get.slow.7, label %bsl.loc.get.fast.6
bsl.loc.get.fast.6:
  store %bsl.Value %slotv.32, ptr %slotp.30, align 8
  br label %bsl.loc.get.join.8
bsl.loc.get.slow.7:
  %st.35 = call i32 @bsl_local_get(ptr %rt, ptr %slots, i32 1, ptr %slotp.30)
  switch i32 %st.35, label %bsl.exit.internal [ i32 0, label %air.cont.9 i32 1, label %bsl.exit.bsl ]
air.cont.9:
  br label %bsl.loc.get.join.8
bsl.loc.get.join.8:
  %slotp.36 = getelementptr inbounds %bsl.Value, ptr %slots, i64 2
  %slotp.37 = getelementptr inbounds %bsl.Value, ptr %slots, i64 3
  %slotp.38 = getelementptr inbounds %bsl.Value, ptr %slots, i64 4
  %binl.39 = load %bsl.Value, ptr %slotp.36, align 8
  %binr.40 = load %bsl.Value, ptr %slotp.37, align 8
  %ltag.41 = extractvalue %bsl.Value %binl.39, 0
  %rtag.42 = extractvalue %bsl.Value %binr.40, 0
  %lint.43 = icmp eq i8 %ltag.41, 3
  %rint.44 = icmp eq i8 %rtag.42, 3
  %bothint.45 = and i1 %lint.43, %rint.44
  br i1 %bothint.45, label %bsl.bin.fast.10, label %bsl.bin.slow.11
bsl.bin.fast.10:
  %l.46 = extractvalue %bsl.Value %binl.39, 2
  %r.47 = extractvalue %bsl.Value %binr.40, 2
  %ovf.48 = call { i64, i1 } @llvm.sadd.with.overflow.i64(i64 %l.46, i64 %r.47)
  %sum.49 = extractvalue { i64, i1 } %ovf.48, 0
  %ov.50 = extractvalue { i64, i1 } %ovf.48, 1
  br i1 %ov.50, label %bsl.bin.slow.11, label %bsl.bin.ok.13
bsl.bin.ok.13:
  %binres.51 = insertvalue %bsl.Value { i8 3, [7 x i8] zeroinitializer, i64 0 }, i64 %sum.49, 2
  store %bsl.Value %binres.51, ptr %slotp.38, align 8
  br label %bsl.bin.join.12
bsl.bin.slow.11:
  %st.52 = call i32 @bsl_binary(ptr %rt, i32 0, ptr %slotp.36, ptr %slotp.37, ptr %slotp.38)
  switch i32 %st.52, label %bsl.exit.internal [ i32 0, label %air.cont.14 i32 1, label %bsl.exit.bsl ]
air.cont.14:
  br label %bsl.bin.join.12
bsl.bin.join.12:
  %slotp.53 = getelementptr inbounds %bsl.Value, ptr %slots, i64 4
  %st.54 = call i32 @bsl_global_set(ptr %rt, i32 0, i32 0, ptr %slotp.53)
  switch i32 %st.54, label %bsl.exit.internal [ i32 0, label %air.cont.15 i32 1, label %bsl.exit.bsl ]
air.cont.15:
  %slotp.55 = getelementptr inbounds %bsl.Value, ptr %slots, i64 5
  %st.56 = call i32 @bsl_global_get(ptr %rt, i32 0, i32 0, ptr %slotp.55)
  switch i32 %st.56, label %bsl.exit.internal [ i32 0, label %air.cont.16 i32 1, label %bsl.exit.bsl ]
air.cont.16:
  %slotp.57 = getelementptr inbounds %bsl.Value, ptr %slots, i64 5
  %retv.58 = load %bsl.Value, ptr %slotp.57, align 8
  store %bsl.Value %retv.58, ptr %bsl.retval, align 8
  br label %bsl.exit.ok
bsl.exit.ok:
  call void @bsl_safepoint(ptr %rt)
  %outnull.59 = icmp eq ptr %out, null
  br i1 %outnull.59, label %bsl.exit.ok.ret, label %bsl.exit.ok.write
bsl.exit.ok.write:
  %ret.60 = load %bsl.Value, ptr %bsl.retval, align 8
  store %bsl.Value %ret.60, ptr %out, align 8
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
