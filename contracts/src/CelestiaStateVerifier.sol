// SPDX-License-Identifier: MIT
pragma solidity ^0.8.26;

import {ISP1Verifier} from "@sp1-contracts/ISP1Verifier.sol";
import {IBlobstreamHeaders} from "./interfaces/IBlobstreamHeaders.sol";

/// @notice Tracks Celestia's application state on an EVM chain.
///
/// Consensus comes from SP1Blobstream: a range is accepted only when its last
/// header is one SP1Blobstream verified. Execution comes from an SP1 proof of
/// the celestia-rs state machine over the range: every header in it is
/// hash-linked to that last header, every block passed ProcessProposal, and
/// executing them on the state proven so far yields `postAppHash`.
///
/// `appHashAfter[h]` is then the app hash of the state after block `h`, the
/// root against which ICS-23 / IAVL proofs of Celestia state can be verified.
contract CelestiaStateVerifier {
    /// @notice Public values of the state transition program
    /// (`celestia_stf_primitives::StfOutput`).
    struct StfOutput {
        bytes32 chainIdHash;
        uint64 startHeight;
        uint64 endHeight;
        bytes32 parentHeaderHash;
        bytes32 startHeaderHash;
        bytes32 endHeaderHash;
        bytes32 preAppHash;
        bytes32 postAppHash;
        bytes32 consensusInputsHash;
    }

    ISP1Verifier public immutable verifier;
    bytes32 public immutable programVKey;
    IBlobstreamHeaders public immutable blobstream;
    bytes32 public immutable chainIdHash;

    /// @notice The last block whose execution is proven.
    uint64 public latestHeight;
    /// @notice Hash of the header at `latestHeight`.
    bytes32 public latestHeaderHash;
    /// @notice App hash after each proven block range's last block.
    mapping(uint64 => bytes32) public appHashAfter;
    /// @notice `consensusInputsHash` of the range ending at each height.
    mapping(uint64 => bytes32) public consensusInputsHashAt;

    event StateUpdated(
        uint64 indexed startHeight,
        uint64 indexed endHeight,
        bytes32 endHeaderHash,
        bytes32 appHash,
        bytes32 consensusInputsHash
    );

    error WrongChain();
    error NotNextRange(uint64 expected, uint64 got);
    error ParentMismatch();
    error PreStateMismatch();
    error HeaderNotInBlobstream(uint64 height);

    /// @param trustedHeight A block whose post-state app hash is trusted.
    /// @param trustedHeaderHash That block's header hash.
    /// @param trustedAppHash The app hash after that block (the next header's `app_hash`).
    constructor(
        ISP1Verifier _verifier,
        bytes32 _programVKey,
        IBlobstreamHeaders _blobstream,
        bytes32 _chainIdHash,
        uint64 trustedHeight,
        bytes32 trustedHeaderHash,
        bytes32 trustedAppHash
    ) {
        verifier = _verifier;
        programVKey = _programVKey;
        blobstream = _blobstream;
        chainIdHash = _chainIdHash;
        latestHeight = trustedHeight;
        latestHeaderHash = trustedHeaderHash;
        appHashAfter[trustedHeight] = trustedAppHash;
    }

    /// @notice Extends the proven state by the block range in `publicValues`.
    function update(bytes calldata publicValues, bytes calldata proof) external {
        StfOutput memory out = abi.decode(publicValues, (StfOutput));
        if (out.chainIdHash != chainIdHash) revert WrongChain();
        if (out.startHeight != latestHeight + 1) {
            revert NotNextRange(latestHeight + 1, out.startHeight);
        }
        if (out.parentHeaderHash != latestHeaderHash) revert ParentMismatch();
        if (out.preAppHash != appHashAfter[latestHeight]) revert PreStateMismatch();
        if (blobstream.blockHeightToHeaderHash(out.endHeight) != out.endHeaderHash) {
            revert HeaderNotInBlobstream(out.endHeight);
        }
        verifier.verifyProof(programVKey, publicValues, proof);

        latestHeight = out.endHeight;
        latestHeaderHash = out.endHeaderHash;
        appHashAfter[out.endHeight] = out.postAppHash;
        consensusInputsHashAt[out.endHeight] = out.consensusInputsHash;
        emit StateUpdated(
            out.startHeight,
            out.endHeight,
            out.endHeaderHash,
            out.postAppHash,
            out.consensusInputsHash
        );
    }
}
