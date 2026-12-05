/*
 * QEMU only (-acpitable file=SSDT-FAKEBAT.aml): a battery and an AC adapter shaped like the Lenovo 83JN's, with
 * fixed values, to test AnathemaBattery and tools/acpi/lenovo-83jn/SSDT-ECAV.aml without the laptop. Same
 * paths (\_SB.PCI0.LPC0.EC0.BAT0, \_SB.ADP0), same units (mWh, the controller counts in 10 mWh), and the same
 * dependence on ECAV: without it _STA fails and the other methods return the firmware's placeholder packages.
 * iasl -D AC builds the variant on external power, charging.
 */
DefinitionBlock ("", "SSDT", 2, "ANTHMA", "FAKEBAT", 0x00000001)
{
    External (\_SB.PCI0, DeviceObj)
    Scope (\_SB.PCI0)
    {
        Device (LPC0)
        {
            Name (_ADR, 0x00140003)
            Device (EC0)
            {
                Name (_HID, EisaId ("PNP0C09"))
                Name (_UID, One)
                Name (ECAV, Zero)
                Name (B1DC, 7000)       // design capacity, 10 mWh
                Name (B1FC, 6500)       // full charge capacity
                Name (B1RC, 4321)       // remaining
                Name (B1DV, 15400)      // design voltage, mV
                Name (B1FV, 15800)      // present voltage
                Name (B1CT, 123)        // cycles
#ifdef AC
                Name (B1ST, 0x02)       // charging
                Name (B1AC, 1500)       // mA
                Name (ADPT, One)
#else
                Name (B1ST, One)        // discharging
                Name (B1AC, 800)
                Name (ADPT, Zero)
#endif
                Device (BAT0)
                {
                    Name (_HID, EisaId ("PNP0C0A"))
                    Name (_UID, One)
                    Name (_PCL, Package () { \_SB })
                    Name (XBIF, Package (0x15)
                    {
                        One, Zero, 0xFFFFFFFF, 0xFFFFFFFF, One, 0xFFFFFFFF, Zero, Zero, Zero, 0x00017318,
                        0xFFFFFFFF, 0xFFFFFFFF, 0x03E8, 0x03E8, 0x64, Zero, "LCFC", "BAT20101001", "LiP", "LENOVO", One
                    })
                    Name (PBST, Package (0x04) { One, 0x0A90, 0x1000, 0x2A30 })
                    Method (_STA, 0, NotSerialized)
                    {
                        If (ECAV)
                        {
                            Local0 = One
                        }
                        If ((Local0 & One))
                        {
                            Return (0x1F)
                        }
                        Return (0x0F)
                    }
                    Method (_BIX, 0, NotSerialized)
                    {
                        If ((ECAV == One))
                        {
                            XBIF [0x02] = (B1DC * 0x0A)
                            XBIF [0x03] = (B1FC * 0x0A)
                            XBIF [0x05] = B1DV
                            XBIF [0x08] = B1CT
                            XBIF [0x10] = "L24D4PK4"
                            XBIF [0x11] = " 4711"
                            XBIF [0x12] = "LiP"
                            XBIF [0x13] = "SMP"
                        }
                        Return (XBIF)
                    }
                    Method (_BST, 0, Serialized)
                    {
                        If ((ECAV == One))
                        {
                            PBST [Zero] = B1ST
                            PBST [One] = ((B1AC * B1FV) / 0x03E8)
                            PBST [0x02] = (B1RC * 0x0A)
                            PBST [0x03] = B1FV
                        }
                        Return (PBST)
                    }
                }
            }
        }
    }
    Scope (\_SB)
    {
        Device (ADP0)
        {
            Name (_HID, "ACPI0003")
            Method (_PSR, 0, NotSerialized)
            {
                If (\_SB.PCI0.LPC0.EC0.ECAV)
                {
                    Return (\_SB.PCI0.LPC0.EC0.ADPT)
                }
                Return (One)
            }
        }
    }
}
