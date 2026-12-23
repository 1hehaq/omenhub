/*
 * An imitation of the BIOS interface of an OMEN, for testing the omenhub module in QEMU.
 *
 * Written from docs/protocol.md, not from HP's tables. It keeps the state a request changes,
 * refuses what the real firmware refuses, aborts on an empty request as the real one does, and
 * prints every request to a debug port so the test can see exactly what was asked. What it
 * leaves out is time: the real one goes by its own fan curve again after two minutes.
 *
 * As it is, it is board 8BCD. NO_LIGHTING leaves out the keyboard, ONE_ZONE makes it one that
 * has a single colour and is lit at 60 %.
 */
DefinitionBlock ("", "SSDT", 2, "OMHUB", "FAKE8BCD", 1)
{
    Scope (\_SB)
    {
        OperationRegion (LOGP, SystemIO, 0x5F0, One)
        Field (LOGP, ByteAcc, NoLock, Preserve) { LOGB, 8 }

        /* One hexadecimal digit, a byte as two of them, a word without leading zeros */
        Method (LOGN, 1, Serialized)
        {
            Local0 = (Arg0 & 0x0F)
            If ((Local0 > 9)) { LOGB = (Local0 + 0x37) } Else { LOGB = (Local0 + 0x30) }
        }
        Method (LOGX, 1, Serialized)
        {
            LOGN ((Arg0 >> 4))
            LOGN (Arg0)
        }

        Device (WMID)
        {
            Name (_HID, "PNP0C14")
            Name (_UID, "OMENHUB")
            Name (_WDG, Buffer ()
            {
                /* 5FB7F034-2C63-45E9-BE91-3D44E2C707E4, method WMAA, one instance */
                0x34, 0xF0, 0xB7, 0x5F, 0x63, 0x2C, 0xE9, 0x45,
                0xBE, 0x91, 0x3D, 0x44, 0xE2, 0xC7, 0x07, 0xE4,
                0x41, 0x41, 0x01, 0x02
            })

            /* What the fans do now, and whether software may say so */
            Name (FANC, 26)
            Name (FANG, 29)
            Name (BYSW, Zero)
            Name (GPUP, Buffer (4) { 0x00, 0x01, 0x01, 0x57 })
            Name (CHRG, Zero)
#ifdef ONE_ZONE
            Name (BLIT, 0xBC)
            Name (CTAB, Buffer (128) { 0x01, 0x12, 0x34, 0x56 })
#else
            Name (BLIT, 0xE4)
            Name (CTAB, Buffer (128)
            {
                0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0, 0, 0, 0, 0, 0, 0,
                0xFA, 0xFA, 0x0F, 0x0F, 0xFA, 0x84, 0xFF, 0x00, 0x00, 0xFF, 0xFF, 0xFF
            })
#endif

            Method (WMAA, 3, Serialized)
            {
                CreateDWordField (Arg2, 0x00, SIGN)
                CreateDWordField (Arg2, 0x04, COMM)
                CreateDWordField (Arg2, 0x08, TYPE)
                CreateDWordField (Arg2, 0x0C, SIZE)
                CreateByteField (Arg2, 0x10, BYT0)
                CreateByteField (Arg2, 0x11, BYT1)
                CreateByteField (Arg2, 0x12, BYT2)
                CreateByteField (Arg2, 0x13, BYT3)

                /* "8 1A.1 FF310000": low digit of the group, type, method, data */
                LOGN (COMM)
                LOGB = 0x20
                LOGX (TYPE)
                LOGB = 0x2E
                LOGN (Arg1)
                LOGB = 0x20
                Local0 = Zero
                While (((Local0 < SIZE) && (Local0 < 128)))
                {
                    LOGX (DerefOf (Arg2 [(0x10 + Local0)]))
                    Local0++
                }
                LOGB = 0x0A

                /* A field of no bits is an error in AML: this aborts, like the real one. */
                CreateField (Arg2, 0x80, (SIZE << 3), DATA)

                /* The method number says how much is answered. */
                Local1 = Zero
                If ((Arg1 == 2)) { Local1 = 4 }
                If ((Arg1 == 3)) { Local1 = 128 }
                Local7 = Buffer ((8 + Local1)) {}
                CreateDWordField (Local7, 0x00, PASS)
                CreateDWordField (Local7, 0x04, CODE)
                PASS = 0x53534150
                If ((SIGN != 0x55434553))
                {
                    CODE = 2
                    Return (Local7)
                }
                CODE = 4

                If ((COMM == 0x01))
                {
                    If ((TYPE == 0x2B)) { CODE = Zero Local7 [8] = CHRG }
                }
                ElseIf ((COMM == 0x02))
                {
                    If ((TYPE == 0x2B))
                    {
                        CODE = Zero
                        If ((BYT1 == 0x05)) { CHRG = 4 }
                        ElseIf ((BYT1 == 0x00)) { CHRG = 0 }
                        Else { CODE = 5 }
                    }
                }
                ElseIf ((COMM == 0x00020008))
                {
                    Switch (ToInteger (TYPE))
                    {
                        Case (0x10) { CODE = Zero Local7 [8] = 2 BYSW = One }
                        /* It only looks at the lowest bit of the mode. */
                        Case (0x1A) { CODE = Zero }
                        Case (0x21)
                        {
                            CODE = Zero
                            Local0 = Zero
                            While ((Local0 < 4))
                            {
                                Local7 [(8 + Local0)] = DerefOf (GPUP [Local0])
                                Local0++
                            }
                        }
                        Case (0x22)
                        {
                            CODE = Zero
                            GPUP [0] = BYT0
                            GPUP [1] = BYT1
                            GPUP [2] = BYT2
                            GPUP [3] = BYT3
                        }
                        Case (0x23)
                        {
                            CODE = Zero
                            If ((BYT0 == Zero)) { Local7 [8] = 34 } Else { Local7 [8] = 39 }
                        }
                        Case (0x27)
                        {
                            CODE = Zero
                            If ((BYT0 && BYSW)) { FANC = 62 FANG = 65 }
                        }
                        Case (0x28) { CODE = Zero Local7 [8] = 0x18 }
                        Case (0x29) { CODE = Zero }
                        Case (0x2D) { CODE = Zero Local7 [8] = FANC Local7 [9] = FANG }
                        Case (0x2E)
                        {
                            CODE = Zero
                            If (BYSW) { FANC = BYT0 FANG = BYT1 }
                        }
                        Case (0x2F)
                        {
                            CODE = Zero
                            Local7 [8] = 2
                            Local7 [9] = 3
                            Local7 [10] = 0  Local7 [11] = 0  Local7 [12] = 0x0F
                            Local7 [13] = 20 Local7 [14] = 23 Local7 [15] = 25
                            Local7 [16] = 62 Local7 [17] = 65 Local7 [18] = 50
                        }
                    }
                }
#ifndef NO_LIGHTING
                ElseIf ((COMM == 0x00020009))
                {
                    Switch (ToInteger (TYPE))
                    {
                        Case (0x01) { CODE = Zero Local7 [8] = 0x07 }
                        Case (0x02)
                        {
                            CODE = Zero
                            Local0 = Zero
                            While ((Local0 < 128))
                            {
                                Local7 [(8 + Local0)] = DerefOf (CTAB [Local0])
                                Local0++
                            }
                        }
                        Case (0x03)
                        {
                            If ((SIZE != 128)) { CODE = 5 }
                            Else { CODE = Zero CTAB = DATA }
                        }
                        Case (0x04) { CODE = Zero Local7 [8] = BLIT }
                        Case (0x05) { CODE = Zero BLIT = BYT0 }
                    }
                }
#endif
                Else { CODE = 3 }
                Return (Local7)
            }
        }
    }
}
