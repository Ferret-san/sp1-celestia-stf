// SPDX-License-Identifier: MIT
pragma solidity ^0.8.26;

/// @notice The part of SP1Blobstream this contract reads: Celestia header
/// hashes that SP1Blobstream has verified by light-client consensus.
interface IBlobstreamHeaders {
    function blockHeightToHeaderHash(uint64 height) external view returns (bytes32);
}
