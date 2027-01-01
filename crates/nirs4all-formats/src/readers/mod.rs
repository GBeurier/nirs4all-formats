use crate::registry::Reader;

// Each entry declares and registers a reader under the same feature gate.
// The :: form registers a type from a separately declared shared module.
macro_rules! register_readers {
    ($($(#[$attr:meta])* $module:ident $(=> $reader:ident)? $(:: $shared:ident)?,)*) => {
        $($(#[$attr])* register_readers!(@module $module $(=> $reader)?);)*
        pub(crate) static READERS: &[&dyn Reader] = &[
            $($(#[$attr])* register_readers!(@reader $module $(=> $reader)? $(:: $shared)?),)*
        ];
    };
    (@module $module:ident => $reader:ident) => { mod $module; };
    (@module $module:ident) => {};
    (@reader $module:ident => $reader:ident) => { &$module::$reader };
    (@reader $module:ident :: $reader:ident) => { &$module::$reader };
}

mod arrays;
// Excluded readers recognize known inputs and report the required feature.
#[cfg(not(all(feature = "fmt-hdf5", feature = "fmt-matlab", feature = "fmt-parquet")))]
mod excluded_stubs;
#[cfg(any(feature = "fmt-hdf5", feature = "mat-arrays"))]
mod hdf5_helpers;
mod labelled_matrix;
#[cfg(feature = "mat-arrays")]
mod mat5;
#[cfg(feature = "mat-arrays")]
mod matlab_arrays;
mod unsb;
mod util;
pub use unsb::{read_unsb_matrix, UnsbMatrix};

register_readers! {
    rod => RodReader,
    jcamp => JcampReader,
    bruker_opus => BrukerOpusReader,
    nicolet_omnic => NicoletOmnicReader,
    perkin_elmer => PerkinElmerReader,
    buchi_nircal => BuchiNircalReader,
    unscrambler => UnscramblerReader,
    winspec => WinSpecReader,
    anasys_axz => AnasysAxzReader,
    foss_nsas_da => FossNsasDaReader,
    foss_winisi => FossWinisiReader,
    viavi_micronir => ViaviMicroNirReader,
    jasco_jws => JascoJwsReader,
    horiba_labspec => HoribaLabSpecReader,
    renishaw_wdf => RenishawWdfReader,
    trivista_tvf => TrivistaTvfReader,
    digitalsurf => DigitalSurfReader,
    erdas_lan => ErdasLanReader,
    hamamatsu_img => HamamatsuImgReader,
    witec_wip => WitecWipReader,
    galactic_spc => GalacticSpcReader,
    envi_sli => EnviSliReader,
    asd => AsdReader,
    avantes_binary => AvantesBinaryReader,
    ocean_optics => OceanOpticsReader,
    msa => MsaReader,
    mzml => MzmlReader,
    #[cfg(feature = "fmt-hdf5")]
    netcdf => NetcdfReader,
    #[cfg(feature = "fmt-hdf5")]
    fgi_xml => FgiXmlReader,
    #[cfg(feature = "fmt-hdf5")]
    allotrope_adf => AllotropeAdfReader,
    #[cfg(feature = "fmt-hdf5")]
    hdf5 => Hdf5Reader,
    #[cfg(not(feature = "fmt-hdf5"))]
    excluded_stubs::ExcludedFgiXmlReader,
    #[cfg(not(feature = "fmt-hdf5"))]
    excluded_stubs::ExcludedHdf5NetcdfReader,
    #[cfg(feature = "fmt-matlab")]
    matlab => MatlabReader,
    #[cfg(not(feature = "fmt-matlab"))]
    excluded_stubs::ExcludedMatlabReader,
    #[cfg(feature = "fmt-openspecy")]
    openspecy => OpenSpecyReader,
    numpy => NumpyReader,
    #[cfg(feature = "fmt-parquet")]
    parquet => ParquetReader,
    #[cfg(not(feature = "fmt-parquet"))]
    excluded_stubs::ExcludedParquetReader,
    animl => AnimlReader,
    siware_api => SiwareApiReader,
    allotrope_asm => AllotropeAsmReader,
    pp_systems => PpSystemsReader,
    excel => ExcelReader,
    scio_csv => ScioCsvReader,
    usgs_aref => UsgsArefReader,
    spectral_table => SpectralTableReader,
    spectral_matrix => SpectralMatrixReader,
    sun_photometer => SunPhotometerReader,
    csv_like => CsvLikeReader,
    bruker_dpt => BrukerDptReader,
    avantes_ascii => AvantesAsciiReader,
    sed => SedReader,
    svc_sig => SvcSigReader,
}

pub use arrays::read_arrays;
#[cfg(feature = "mat-arrays")]
pub use arrays::read_pinned_mat5;
pub use envi_sli::{
    open_envi_scene, read_envi_calibration, EnviByteOrder, EnviCalibration, EnviInterleave,
    EnviLayoutExpectation, EnviScene, EnviSceneOptions,
};
#[cfg(any(feature = "fmt-hdf5", feature = "mat-arrays"))]
pub use hdf5_helpers::open_hdf5_bytes;

#[cfg(feature = "fmt-parquet")]
pub use self::parquet::parquet_batches;
#[cfg(feature = "fmt-matlab")]
pub use matlab::{read_fertigation_dso, read_mat5_struct_fields, Mat5Field, Mat5StructFields};
