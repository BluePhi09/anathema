/*
 * Lenovo 83JN (IdeaPad, Ryzen AI 7 350): lets the firmware's battery and adapter methods answer under macOS.
 *
 * They return fixed defaults until EC0.ECAV is 1, and BAT0._STA fails outright (it reads a local it only sets
 * with ECAV). The firmware sets ECAV in EC0._REG (3, 1), which an OS calls when its embedded controller driver
 * takes the EmbeddedControl region. Apple's AppleACPIEC is not in our collection, so nothing does. The values
 * themselves (B1ST, B1RC, B1FC, ADPT ...) are in ERAX, a SystemMemory region at 0xFEEC0400, which needs no
 * driver. The only EmbeddedControl field, VCMD, stays unreadable: methods that use it fail as before.
 *
 * Machine-specific: the path below is this laptop's. Not needed, and harmless to leave out, elsewhere.
 * iasl -p SSDT-ECAV SSDT-ECAV.dsl, then \anathema\acpi\SSDT-ECAV.aml on the boot volume.
 */
DefinitionBlock ("", "SSDT", 2, "ANTHMA", "ECAV", 0x00000001)
{
    External (\_SB.PCI0.LPC0.EC0.ECAV, IntObj)
    Scope (\_SB)
    {
        Device (ANAV)
        {
            Name (_HID, "ANTH0001")
            Method (_STA, 0, NotSerialized)
            {
                If (_OSI ("Darwin"))
                {
                    Return (0x0B)
                }
                Return (Zero)
            }
            // runs once when the namespace is initialised, and only where _STA says present
            Method (_INI, 0, NotSerialized)
            {
                \_SB.PCI0.LPC0.EC0.ECAV = One
            }
        }
    }
}
