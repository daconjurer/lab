"""An ordinary Opentrons protocol, as it would run on a real Flex: 200 µL from three wells to another plate."""

requirements = {"robotType": "Flex", "apiLevel": "2.20"}


def run(protocol):
    tips = protocol.load_labware("opentrons_flex_96_tiprack_1000ul", "B2")
    source = protocol.load_labware("corning_96_wellplate_360ul_flat", "C1")
    target = protocol.load_labware("corning_96_wellplate_360ul_flat", "C2")
    protocol.load_trash_bin("A3")
    pipette = protocol.load_instrument("flex_1channel_1000", "right", tip_racks=[tips])
    for well in ("A1", "B1", "C1"):
        pipette.transfer(200, source[well], target[well])
