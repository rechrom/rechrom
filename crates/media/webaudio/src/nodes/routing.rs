//! ChannelSplitterHandler and ChannelMergerHandler.

use super::RenderArgs;
use crate::audio_bus::AudioBus;

/// ChannelSplitterHandler::Process: output i is input channel i (silence
/// past the input's channels).
pub(crate) fn ProcessSplitter(args: &mut RenderArgs<'_>, outputs: &mut [AudioBus]) {
    let input = &args.inputs[0];
    for (index, output) in outputs.iter_mut().enumerate() {
        output.SetNumberOfChannels(1);
        if index < input.NumberOfChannels() {
            output.ChannelMut(0).copy_from_slice(input.Channel(index));
        } else {
            output.Zero();
        }
    }
}

/// ChannelMergerHandler::Process: output channel i is input i's (mono)
/// channel.
pub(crate) fn ProcessMerger(args: &mut RenderArgs<'_>, outputs: &mut [AudioBus]) {
    let output = &mut outputs[0];
    output.SetNumberOfChannels(args.inputs.len());
    for (index, input) in args.inputs.iter().enumerate() {
        output.ChannelMut(index).copy_from_slice(input.Channel(0));
    }
}
