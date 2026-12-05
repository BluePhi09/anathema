/*
 * QEMU only (-acpitable file=SSDT-FAKEEC0.aml): an embedded controller named EC0 as laptops have, which QEMU's
 * own tables lack. With it the kexts that wait for a device named "EC" behave as on a laptop. No region
 * handler use: nothing in it touches ports 0x62/0x66.
 */
DefinitionBlock ("", "SSDT", 2, "ANTHMA", "FAKEEC0", 0x00000001)
{
    External (\_SB.PCI0, DeviceObj)
    Scope (\_SB.PCI0)
    {
        Device (EC0)
        {
            Name (_HID, EisaId ("PNP0C09"))
            Name (_UID, One)
            Name (_GPE, 0x0A)
            Name (_CRS, ResourceTemplate ()
            {
                IO (Decode16, 0x0062, 0x0062, 0x00, 0x01)
                IO (Decode16, 0x0066, 0x0066, 0x00, 0x01)
            })
            Method (_STA, 0, NotSerialized) { Return (0x0F) }
        }
    }
}
