// SPDX-License-Identifier: MIT
pragma solidity ^0.8.26;

import {Test} from "forge-std/Test.sol";
import {SP1MockVerifier} from "@sp1-contracts/SP1MockVerifier.sol";
import {ISP1Verifier} from "@sp1-contracts/ISP1Verifier.sol";
import {CelestiaStateVerifier} from "../src/CelestiaStateVerifier.sol";
import {IBlobstreamHeaders} from "../src/interfaces/IBlobstreamHeaders.sol";

contract MockBlobstream is IBlobstreamHeaders {
    mapping(uint64 => bytes32) public blockHeightToHeaderHash;

    function set(uint64 height, bytes32 header) external {
        blockHeightToHeaderHash[height] = header;
    }
}

contract CelestiaStateVerifierTest is Test {
    bytes32 constant CHAIN = keccak256("chain");
    MockBlobstream blobstream;
    CelestiaStateVerifier stf;

    function setUp() public {
        blobstream = new MockBlobstream();
        stf = new CelestiaStateVerifier(
            ISP1Verifier(address(new SP1MockVerifier())),
            bytes32(uint256(1)),
            blobstream,
            CHAIN,
            9,
            bytes32("header9"),
            bytes32("state9")
        );
    }

    function output(uint64 start, uint64 end)
        internal
        pure
        returns (CelestiaStateVerifier.StfOutput memory)
    {
        return CelestiaStateVerifier.StfOutput({
            chainIdHash: CHAIN,
            startHeight: start,
            endHeight: end,
            parentHeaderHash: bytes32("header9"),
            startHeaderHash: bytes32("header10"),
            endHeaderHash: bytes32("header14"),
            preAppHash: bytes32("state9"),
            postAppHash: bytes32("state14"),
            consensusInputsHash: bytes32("inputs")
        });
    }

    function test_update() public {
        blobstream.set(14, bytes32("header14"));
        stf.update(abi.encode(output(10, 14)), "");
        assertEq(stf.latestHeight(), 14);
        assertEq(stf.latestHeaderHash(), bytes32("header14"));
        assertEq(stf.appHashAfter(14), bytes32("state14"));
    }

    function test_rejectsHeaderUnknownToBlobstream() public {
        vm.expectRevert(
            abi.encodeWithSelector(CelestiaStateVerifier.HeaderNotInBlobstream.selector, 14)
        );
        stf.update(abi.encode(output(10, 14)), "");
    }

    function test_rejectsGap() public {
        blobstream.set(14, bytes32("header14"));
        vm.expectRevert(abi.encodeWithSelector(CelestiaStateVerifier.NotNextRange.selector, 10, 11));
        stf.update(abi.encode(output(11, 14)), "");
    }

    function test_rejectsWrongPreState() public {
        blobstream.set(14, bytes32("header14"));
        CelestiaStateVerifier.StfOutput memory out = output(10, 14);
        out.preAppHash = bytes32("other");
        vm.expectRevert(CelestiaStateVerifier.PreStateMismatch.selector);
        stf.update(abi.encode(out), "");
    }

    function test_rejectsForkedParent() public {
        blobstream.set(14, bytes32("header14"));
        CelestiaStateVerifier.StfOutput memory out = output(10, 14);
        out.parentHeaderHash = bytes32("fork");
        vm.expectRevert(CelestiaStateVerifier.ParentMismatch.selector);
        stf.update(abi.encode(out), "");
    }

    /// Public values the SP1 program committed for blocks 10..=14 of
    /// celestia-rs's recorded Go devnet `blob` scenario
    /// (`devnet --scenario blob --start 10 --end 14 --mode execute`).
    bytes constant DEVNET_BLOB_10_14 =
        hex"ea202c91f636307f5cc167defc0757737cdd91a289982ebd0988b76424438377000000000000000000000000000000000000000000000000000000000000000a000000000000000000000000000000000000000000000000000000000000000ed64e2c98b29e431c87ae614ecc0124e6b12b520f4ba8008a24735636832b2a1e4d2c1a115411980f18f120013ad745a7461b141e6446bed046bbc6bd8fa629a86209fb3886a9c4281c891cdda836cf7eb7ed0abefbccc417198ce0242dfd87e467c62e5630401bfc6543c92672018e8402a43028d6739eab2feaadcec24603c7fa8a530b6366fea60118b65b6f182bf2eefc00e44fdc6b2294df808dfc0cc9feef52bd2054d66060d75946bea2bf52ce3fa43fe813913a8a87aea31b8b697063";

    function test_acceptsProgramOutput() public {
        CelestiaStateVerifier.StfOutput memory out =
            abi.decode(DEVNET_BLOB_10_14, (CelestiaStateVerifier.StfOutput));
        assertEq(out.startHeight, 10);
        assertEq(out.endHeight, 14);
        assertEq(out.preAppHash, 0x67c62e5630401bfc6543c92672018e8402a43028d6739eab2feaadcec24603c7);
        assertEq(
            out.postAppHash, 0xfa8a530b6366fea60118b65b6f182bf2eefc00e44fdc6b2294df808dfc0cc9fe
        );

        CelestiaStateVerifier devnet = new CelestiaStateVerifier(
            ISP1Verifier(address(new SP1MockVerifier())),
            bytes32(uint256(1)),
            blobstream,
            out.chainIdHash,
            9,
            out.parentHeaderHash,
            out.preAppHash
        );
        blobstream.set(14, out.endHeaderHash);
        devnet.update(DEVNET_BLOB_10_14, "");
        assertEq(devnet.appHashAfter(14), out.postAppHash);
    }
}
